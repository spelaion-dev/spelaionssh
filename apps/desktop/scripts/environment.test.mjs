// How a session shows its environment type (src/environment.ts, SSH-131): the tint is the
// theme's own tokens mixed, and a tinted terminal keeps its text's contrast in both themes.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { badgeClass, contrast, environmentName, TINT_MIN_CONTRAST, TINT_SHARE, tinted } from "../src/environment.ts";
import { translator } from "./texts.mjs";

const css = readFileSync(new URL("../src/styles.css", import.meta.url), "utf8");

/** The tokens of a theme's block (`:root {` or `:root[data-theme="dark"] {`). */
function tokens(selector) {
  const start = css.indexOf(`${selector} {`);
  assert.ok(start >= 0, selector);
  const block = css.slice(start, css.indexOf("\n}", start));
  return Object.fromEntries([...block.matchAll(/(--[a-z-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
}

const light = tokens(":root");
const dark = { ...light, ...tokens(':root[data-theme="dark"]') };
const TONES = ["neutral", "green", "blue", "amber", "red"];

test("a tinted terminal keeps its text's contrast with every tone, in both themes", () => {
  for (const [name, theme] of [["light", light], ["dark", dark]]) {
    for (const tone of TONES) {
      const background = tinted(theme["--terminal-bg"], theme[`--tone-${tone}`]);
      assert.notEqual(background, theme["--terminal-bg"], `${name} ${tone}: no tint`);
      const ratio = contrast(theme["--terminal-fg"], background);
      assert.ok(ratio !== null && ratio >= TINT_MIN_CONTRAST, `${name} ${tone}: ${ratio?.toFixed(2)} on ${background}`);
    }
  }
});

test("the tint mixes the tokens, and leaves a color it cannot read as it is", () => {
  assert.equal(tinted("#000000", "#ffffff", 0.5), "#808080");
  assert.equal(tinted("#102030", "#102030"), "#102030");
  assert.equal(tinted("rgba(0,0,0,1)", "#ffffff"), "rgba(0,0,0,1)");
  assert.ok(TINT_SHARE > 0 && TINT_SHARE < 0.5);
  assert.equal(contrast("#000000", "#ffffff"), 21);
  assert.equal(contrast("#777777", "#777777"), 1);
  assert.equal(contrast("red", "#ffffff"), null);
});

test("a built-in type's name is worded in the interface's language; a written one is as written (ADR-027)", () => {
  const expected = {
    en: { dev: "Development", test: "Test", prod: "Production" },
    es: { dev: "Desarrollo", test: "Pruebas", prod: "Producción" },
  };
  for (const [locale, names] of Object.entries(expected)) {
    const t = translator(locale);
    for (const [id, name] of Object.entries(names)) assert.equal(environmentName(t, { kind: "builtIn", id }), name, `${locale}: ${id}`);
    // A team's own word, even one that reads like a built-in name, is never translated.
    assert.equal(environmentName(t, { kind: "written", text: "Test" }), "Test", locale);
    assert.equal(environmentName(t, { kind: "written", text: "Prod EU" }), "Prod EU", locale);
  }
});

test("Production's badge is the only solid one, by the core's built-in type and never by a written name", () => {
  assert.equal(badgeClass({ name: { kind: "builtIn", id: "prod" }, tone: "red" }), "badge badge-solid tone-red");
  assert.equal(badgeClass({ name: { kind: "builtIn", id: "dev" }, tone: "green" }), "badge tone-green");
  assert.equal(badgeClass({ name: { kind: "builtIn", id: "test" }, tone: "amber" }), "badge tone-amber");
  assert.equal(badgeClass({ name: { kind: "written", text: "prod" }, tone: "red" }), "badge tone-red");
});
