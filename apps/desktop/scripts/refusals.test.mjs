// The configuration's refusals, a file that does not load and a connection test's failed part,
// worded in each language from their typed reasons (SSH-153): every value as it came, and no
// English sentence left in the Spanish interface.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { checkStepText, errorDetail } from "../src/connections.ts";
import { sayText } from "../src/sessionState.ts";

/** A `t` of one language, as i18next fills `{{placeholders}}`; a missing value fails. */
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

const problem = {
  file: "/p/servers/web.toml",
  line: 3,
  column: 7,
  reason: { kind: "toml", detail: "invalid type: string \"x\", expected u16" },
};

/** Each refusal, and the values its sentence must keep as they came. */
const refusals = [
  [{ kind: "folderNotOpen", folder: "/teams/ops" }, ["/teams/ops"]],
  [{ kind: "needsReview", item: "servers/web.toml" }, ["servers/web.toml"]],
  [{ kind: "taken", file: "/p/servers/web.toml" }, ["/p/servers/web.toml"]],
  ...["empty", "emptyPart", "dotName", "badCharacter", "spaceOrDot", "reserved", "underscore"].map((why) => [
    { kind: "invalidId", id: "con", problem: why },
    ["con"],
  ]),
  [{ kind: "wrongVersion", expected: 1, found: 9 }, ["1", "9"]],
  [{ kind: "fileDoesNotLoad", problem }, ["/p/servers/web.toml:3:7", problem.reason.detail]],
  [{ kind: "trustFileDoesNotLoad", problem }, ["/p/servers/web.toml:3:7", problem.reason.detail]],
  [{ kind: "changedSinceShown", item: "servers/web.toml" }, ["servers/web.toml"]],
  [{ kind: "wouldNotReadBack", file: "/p/servers/web.toml", detail: "a value differs" }, ["/p/servers/web.toml", "a value differs"]],
  [{ kind: "io", file: "/p/servers/web.toml", detail: "Access is denied. (os error 5)" }, ["/p/servers/web.toml", "Access is denied. (os error 5)"]],
  [{ kind: "invalidFolderName", name: "../up", problem: "badCharacter" }, ["../up"]],
  [{ kind: "invalidFolderName", name: ".git", problem: "hidden" }, [".git"]],
  [{ kind: "folderNotFound", path: "prod/eu" }, ["prod/eu"]],
  [{ kind: "folderTaken", path: "prod/eu" }, ["prod/eu"]],
  [{ kind: "folderIntoItself" }, []],
  [{ kind: "folderHasLink", file: "/p/servers/prod/out" }, ["/p/servers/prod/out"]],
  [{ kind: "folderUsedByClusters", clusters: ["shop", "lab/k3s"] }, ["shop, lab/k3s"]],
  [{ kind: "folderChanged", servers: 12, folders: 3 }, ["12", "3"]],
  [{ kind: "folderInUse", servers: ["prod/web", "prod/db"] }, ["prod/web, prod/db"]],
  [{ kind: "usedByClusters", clusters: ["shop", "lab/k3s"] }, ["shop, lab/k3s"]],
  [{ kind: "inUse" }, []],
  [{ kind: "leftAccessChanged" }, []],
];

/** English words that must not be left in a Spanish sentence (values aside). */
const ENGLISH = ["Could not", "not saved", "the file", "its file", "does not load", "team folder", "cannot", "Review", "is not"];

test("every refusal of a save, a move or a delete reads whole in each language, with its values", () => {
  for (const locale of LOCALES) {
    const t = translator(locale);
    for (const [reason, kept] of refusals) {
      const line = sayText(t, errorDetail({ kind: "refused", reason }));
      assert.ok(!line.includes("{{"), `${locale} ${reason.kind}: ${line}`);
      for (const value of kept) assert.ok(line.includes(value), `${locale} ${reason.kind}: ${value} in ${line}`);
    }
  }
  const es = translator("es");
  for (const [reason, kept] of refusals) {
    let line = sayText(es, errorDetail({ kind: "refused", reason }));
    for (const value of kept) line = line.replaceAll(value, "");
    for (const english of ENGLISH) assert.ok(!line.includes(english), `es ${reason.kind}: ${line}`);
  }
});

test("a connection's file that does not load names where and why, in each language", () => {
  const en = sayText(translator("en"), errorDetail({ kind: "doesNotLoad", problem }));
  assert.equal(
    en,
    "its file does not load, so it is left as it is: /p/servers/web.toml:3:7: it is not valid TOML: invalid type: string \"x\", expected u16",
  );
  const es = sayText(translator("es"), errorDetail({ kind: "doesNotLoad", problem }));
  assert.equal(
    es,
    "su archivo no se carga, así que se deja como está: /p/servers/web.toml:3:7: no es TOML válido: invalid type: string \"x\", expected u16",
  );
});

test("a refused save reads fully in Spanish inside the page's own sentence", () => {
  const t = translator("es");
  const said = sayText(t, errorDetail({ kind: "refused", reason: { kind: "invalidId", id: "con", problem: "reserved" } }));
  assert.equal(said, "«con» no puede ser el nombre de una conexión: Windows reserva ese nombre.");
});

test("a connection test's failed part is worded as a session that did not connect", () => {
  const step = {
    part: { kind: "hop", number: 2, host: "nowhere", port: 22 },
    outcome: { kind: "failed", failure: { kind: "timeout", hop: { number: 2, host: "nowhere" }, seconds: 15 } },
  };
  const { outcome } = checkStepText(step);
  assert.equal(sayText(translator("en"), outcome), "Failed: Hop 2 (nowhere) did not answer in 15 s.");
  const es = sayText(translator("es"), outcome);
  assert.ok(es.startsWith("Falló: ") && es.includes("2") && es.includes("nowhere") && es.includes("15"), es);
  for (const english of ["Failed", "Hop ", "did not"]) assert.ok(!es.includes(english), es);
});

test("what may still be running after its time limit is said to be, in each language", () => {
  const may = { en: "may still be running", es: "puede que siga en marcha" };
  for (const problem of [{ kind: "timedOut", seconds: 60 }, { kind: "notStopped", seconds: 60 }]) {
    for (const [part, failure] of [
      [{ kind: "tool", name: "vpn" }, { kind: "beforeConnect", tool: "vpn", problem }],
      [
        { kind: "program", profile: "work", program: "vpn" },
        { kind: "profileProgram", profile: "work", program: "vpn", problem },
      ],
    ]) {
      const { outcome } = checkStepText({ part, outcome: { kind: "failed", failure } });
      for (const [locale, words] of Object.entries(may)) {
        const line = sayText(translator(locale), outcome);
        assert.ok(line.includes("vpn") && line.includes("60") && line.includes(words), line);
      }
    }
  }
});

test("a connection test shows what the server's tool wrote beside it, and points nowhere else for it", () => {
  const elsewhere = { en: "above", es: "arriba" };
  for (const problem of [
    { kind: "exited", code: 4 },
    { kind: "ended" },
    { kind: "timedOut", seconds: 60 },
    { kind: "notStopped", seconds: 60 },
  ]) {
    const failure = { kind: "beforeConnect", tool: "vpn", problem };
    const { outcome } = checkStepText({ part: { kind: "tool", name: "vpn" }, outcome: { kind: "failed", failure }, said: "no route" });
    for (const [locale, word] of Object.entries(elsewhere)) {
      const line = sayText(translator(locale), outcome);
      assert.ok(line.includes("vpn") && line.includes("no route") && !line.includes(word), line);
    }
  }
});
