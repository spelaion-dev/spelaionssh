// The keys and agents page's logic (src/keysPage.ts, SSH-135): what each key and agent says, in
// both languages, and which agents a key may be loaded into.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { agentName, agentStatus, keyFileText, keyUseText, loadableInto, noAgentHelp } from "../src/keysPage.ts";

const read = { kind: "read", algorithm: "ssh-ed25519", fingerprint: "SHA256:abc" };
const KEYS = [
  { path: "/k/a", file: read, servers: ["Web", "Db"], default: false, unlocked: true, inAgents: ["openSsh"] },
  { path: "/k/b", file: { kind: "missing" }, servers: [], default: true, unlocked: false, inAgents: [] },
  { path: "/k/c", file: { kind: "unreadable" }, servers: [], default: false, unlocked: false, inAgents: [] },
];
const AGENTS = [
  { kind: "openSsh", state: { state: "answering", keys: [{ algorithm: "ssh-ed25519", fingerprint: "SHA256:abc", comment: "", certificate: false }] } },
  { kind: "pageant", state: { state: "notRunning", why: "it does not answer" } },
  { kind: "sshAgent", state: { state: "failed", message: "broken pipe" } },
];

test("every text of the page exists in English and Spanish, with its placeholders", () => {
  const shown = [
    ...KEYS.flatMap((key) => [keyFileText(key), keyUseText(key)]),
    ...AGENTS.flatMap((agent) => [agentName(agent.kind), agentStatus(agent)]),
    noAgentHelp([AGENTS[1]]),
    noAgentHelp([AGENTS[2]]),
  ];
  const fixed = ["keysTitle", "none", "inAgent", "unlocked", "lock", "locked", "load", "loadTitle", "loadBody", "loadConfirm", "loaded", "notLoaded", "agentsTitle", "agentKey", "refresh", "couldNotRead"];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const part of shown) {
      assert.ok(texts[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const key of fixed) assert.ok(texts[`keys.${key}`], `${locale}: keys.${key}`);
    assert.ok(texts["settings.keys"], `${locale}: settings.keys`);
  }
});

test("a key says who uses it: its servers, the default keys, or nobody", () => {
  assert.deepEqual(keyUseText(KEYS[0]).values, { names: "Web, Db" });
  assert.equal(keyUseText(KEYS[1]).key, "keys.default");
  assert.equal(keyUseText(KEYS[2]).key, "keys.unused");
});

test("a key is loaded only into an agent that answers and does not hold it, and never when its file is missing", () => {
  const pageant = { kind: "pageant", state: { state: "answering", keys: [] } };
  assert.deepEqual(loadableInto(KEYS[0], [...AGENTS, pageant]), ["pageant"]);
  assert.deepEqual(loadableInto(KEYS[1], [pageant]), []);
  assert.deepEqual(loadableInto(KEYS[2], [pageant]), ["pageant"]);
  assert.deepEqual(loadableInto(KEYS[2], AGENTS), ["openSsh"]);
  assert.deepEqual(loadableInto(KEYS[2], AGENTS.slice(1)), []);
});

test("with no agent answering the page says how to start the system's own, for this system", () => {
  assert.equal(noAgentHelp(AGENTS), null);
  assert.equal(noAgentHelp([AGENTS[1]])?.key, "keys.noAgentWindows");
  assert.equal(noAgentHelp([AGENTS[2]])?.key, "keys.noAgentUnix");
});
