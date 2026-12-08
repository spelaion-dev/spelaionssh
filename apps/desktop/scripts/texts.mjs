// The interface's texts for the tests that need no window: a `t` of one language, as i18next
// fills `{{placeholders}}`, and an environment type's name worded with it (ADR-027).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { flatten } from "./check-i18n.mjs";
import { environmentName } from "../src/environment.ts";

/** A `t` of `locale` over `locales/<locale>/shell.json`; a missing key fails the test. */
export function translator(locale) {
  const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
  return (key, values = {}) => {
    const text = texts[key.replace(/^shell:/, "")];
    assert.ok(text, `${locale}: ${key}`);
    return text.replace(/\{\{(\w+)\}\}/g, (_, name) => String(values[name]));
  };
}

/** An environment type's name as the interface in `locale` words it. */
export function typeNameIn(locale) {
  const t = translator(locale);
  return (name) => environmentName(t, name);
}

/** The built-in `prod`, as the core gives its name. */
export const PROD_NAME = { kind: "builtIn", id: "prod" };
