// A file that does not load, worded in each language (src/problems.ts, SSH-153).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { problemText, whereOf } from "../src/problems.ts";

/** A `t` of one language, as i18next fills `{{placeholders}}`. */
function translator(locale) {
  const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
  return (key, values = {}) => {
    const text = texts[key.replace(/^shell:/, "")];
    assert.ok(text, `${locale}: ${key}`);
    return text.replace(/\{\{(\w+)\}\}/g, (_, name) => String(values[name]));
  };
}

const reasons = [
  { kind: "couldNotRead", detail: "Access is denied. (os error 5)" },
  { kind: "folderCouldNotRead", detail: "Access is denied. (os error 5)" },
  { kind: "nameNotText" },
  { kind: "unknownField", field: "hots" },
  { kind: "missingField", field: "host" },
  { kind: "toml", detail: "invalid type: string \"x\", expected u16" },
  { kind: "missingSchemaVersion", expected: 1 },
  { kind: "newerVersion", found: "2", reads: 1 },
  { kind: "wrongSchemaVersion", expected: 1, found: null },
  { kind: "wrongSchemaVersion", expected: 1, found: "0" },
  { kind: "maskTooMany", type_id: "critical", max: 100 },
  { kind: "maskEmpty", type_id: "critical", number: 2 },
  { kind: "maskTooLong", type_id: "critical", number: 2, pattern: "xxx…", max: 128 },
  { kind: "maskHiddenCharacters", type_id: "critical", number: 2, pattern: "a\\u{200b}" },
  { kind: "other", detail: "a folder has no `host`" },
];

test("every reason reads whole in each language, with its values as they were", () => {
  const [english, spanish] = LOCALES.map(translator);
  for (const reason of reasons) {
    const problem = { file: "/p/servers/web.toml", line: 3, column: 7, reason };
    const en = problemText(english, problem);
    const es = problemText(spanish, problem);
    for (const text of [en, es]) {
      assert.ok(!text.includes("{{"), text);
      assert.ok(text.startsWith("/p/servers/web.toml:3:7: "), text);
      for (const value of Object.values(reason).filter((v) => v !== reason.kind && v !== null)) {
        assert.ok(text.includes(String(value)), `${text} lacks ${value}`);
      }
    }
    // Only what is given as is (another program's words, a sentence not typed yet) may read
    // the same; everything SpelaionSSH says is worded in Spanish.
    if (reason.kind !== "other") assert.notEqual(en, es, reason.kind);
  }
});

test("where a problem is: as much of file, line and column as is known", () => {
  assert.equal(whereOf({ file: "f", line: null, column: null }), "f");
  assert.equal(whereOf({ file: "f", line: 2, column: null }), "f:2");
  assert.equal(whereOf({ file: "f", line: 2, column: 5 }), "f:2:5");
});
