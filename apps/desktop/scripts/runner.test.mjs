// The command runner's words (SSH-246): why a server's command never started, and why a plan was
// refused, come from the core as typed reasons and are worded here in English and Spanish. Every
// kind has an example, every value comes through as it came, and no English sentence is left in
// the Spanish line.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten } from "./check-i18n.mjs";
import { planRefusalText, rowText } from "../src/runner.ts";

/** A `t` of one language, as i18next fills `{{placeholders}}`; a missing key or value fails. */
function translator(locale) {
  const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
  return (key, values = {}) => {
    const text = texts[key.replace(/^shell:/, "")];
    assert.ok(text, `${locale}: ${key}`);
    return text.replace(/\{\{(\w+)\}\}/g, (_, name) => {
      assert.ok(name in values, `${locale}: ${key} has no value for {{${name}}}`);
      return String(values[name]);
    });
  };
}

/** The kinds a union of the bindings names, so a new one with no example here fails. */
function kindsOf(type) {
  const bindings = readFileSync(resolve(import.meta.dirname, "../src/bindings.ts"), "utf8");
  const start = bindings.indexOf(`export type ${type} =`);
  assert.ok(start >= 0, type);
  const end = bindings.indexOf("\nexport type", start + 1);
  const body = bindings.slice(start, end).replace(/\/\*[\s\S]*?\*\//g, "");
  return new Set([...body.matchAll(/kind: "(\w+)"/g)].map((match) => match[1]));
}

const REJECTED = { kind: "hostKeyRejected", hop: { number: 2, host: "bastion.example" } };
const SAID = "kex_exchange_identification: read: Connection reset";

/** Each reason a server is not reached for, with the values its words must keep. */
const NOT_REACHED = [
  [{ kind: "notSsh" }, []],
  [{ kind: "unresolved", error: { kind: "teamFolderUntrusted", folder: "/srv/team" } }, ["/srv/team"]],
  [{ kind: "unreached", failure: REJECTED, said: null }, ["bastion.example"]],
  [{ kind: "unreached", failure: REJECTED, said: SAID }, ["bastion.example", SAID]],
  [{ kind: "noFreeSession", detail: "administratively prohibited" }, ["administratively prohibited"]],
  [{ kind: "noTerminal", failure: REJECTED }, ["bastion.example"]],
  [{ kind: "notStarted", failure: REJECTED }, ["bastion.example"]],
];

test("why a server was not reached is said in both languages, with its values", () => {
  assert.deepEqual(new Set(NOT_REACHED.map(([why]) => why.kind)), kindsOf("NotReachedItem_Serialize"));
  for (const [why, values] of NOT_REACHED) {
    const en = rowText(translator("en"), { state: "unreachable", why });
    const es = rowText(translator("es"), { state: "unreachable", why });
    assert.equal(en.failed, true);
    for (const value of values) {
      assert.ok(en.state.includes(value), `en ${why.kind}: ${en.state}`);
      assert.ok(es.state.includes(value), `es ${why.kind}: ${es.state}`);
    }
    assert.notEqual(en.state, es.state, why.kind);
    assert.ok(en.state.startsWith("Not reached: "), en.state);
    assert.ok(es.state.startsWith("No alcanzado: "), es.state);
    // No English sentence of the core is left in the Spanish line.
    for (const english of ["could not", "cannot", "the server", "the command", "Telnet device has"]) {
      assert.ok(!es.state.includes(english), `es ${why.kind}: ${es.state}`);
    }
  }
});

/** Each refusal of a plan, with the values its words must keep. */
const REFUSALS = [
  [{ kind: "noServers" }, []],
  [{ kind: "refused", servers: [{ key: { folder: "/t", id: "a" }, name: "x; id", field: "name", reason: { kind: "onlyDots" } }] }, ["x; id"]],
  [{ kind: "invalid", problem: { kind: "lineNotAVariable", name: "HOME" } }, ["HOME"]],
  [{ kind: "controlCharacter", server: "web-1" }, ["web-1"]],
  [{ kind: "noValue", server: "web-1", field: "host" }, ["web-1", "${server.host}"]],
  [{ kind: "notSsh", server: "router" }, ["router"]],
  [{ kind: "unknown", server: "team/web", error: { kind: "teamFolderUntrusted", folder: "/srv/team" } }, ["team/web", "/srv/team"]],
];

test("why a run was refused is said in both languages, with its values", () => {
  assert.deepEqual(new Set(REFUSALS.map(([refusal]) => refusal.kind)), kindsOf("PlanRefusal_Serialize"));
  for (const [refusal, values] of REFUSALS) {
    const en = planRefusalText(translator("en"), refusal);
    const es = planRefusalText(translator("es"), refusal);
    for (const value of values) {
      assert.ok(en.includes(value), `en ${refusal.kind}: ${en}`);
      assert.ok(es.includes(value), `es ${refusal.kind}: ${es}`);
    }
    assert.notEqual(en, es, refusal.kind);
  }
});
