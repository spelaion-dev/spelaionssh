// Color schemes on the page (src/schemes.ts, SSH-49).
import assert from "node:assert/strict";
import { test } from "node:test";
import { chooseScheme, duplicateOf, isColor, terminalColors } from "../src/schemes.ts";

const scheme = (id, builtin = false) => ({
  id,
  builtin,
  colors: { name: id, background: "#000000", foreground: "#ffffff", cursor: "#ff0000", selection: "#0000ff40", ansi: Array.from({ length: 16 }, (_, i) => `#0000${String(i).padStart(2, "0")}`) },
});
const all = [scheme("light", true), scheme("dark", true), scheme("prod-red")];

test("a session uses its files' scheme, else the default; one the person lacks falls back and says so", () => {
  const id = (choice) => choice.scheme?.id ?? null;
  assert.deepEqual([id(chooseScheme(all, "prod-red", "system")), chooseScheme(all, "prod-red", "system").missing], ["prod-red", null]);
  assert.deepEqual([id(chooseScheme(all, "team-blue", "dark")), chooseScheme(all, "team-blue", "dark").missing], ["dark", "team-blue"]);
  assert.equal(id(chooseScheme(all, null, "system")), null, "the app's own of its theme");
  assert.equal(id(chooseScheme(all, null, "prod-red")), "prod-red");
  assert.equal(id(chooseScheme(all, "system", "prod-red")), null);
});

test("xterm.js gets every color of a scheme, its 16 by name", () => {
  const theme = terminalColors(scheme("x").colors);
  assert.equal(theme.background, "#000000");
  assert.equal(theme.selectionBackground, "#0000ff40");
  assert.equal(theme.cursorAccent, "#000000");
  assert.equal(theme.black, "#000000");
  assert.equal(theme.brightWhite, "#000015");
});

test("a duplicate gets a free id and its own name, and changing it leaves the original alone", () => {
  const copy = duplicateOf(all[1], ["light", "dark", "dark-copy"], "Spelaion dark (copy)");
  assert.equal(copy.id, "dark-copy-2");
  assert.equal(copy.colors.name, "Spelaion dark (copy)");
  copy.colors.ansi[0] = "#123456";
  assert.equal(all[1].colors.ansi[0], "#000000");
  assert.ok(isColor("#a1b2c3") && isColor("#A1B2C3FF") && !isColor("#abc") && !isColor("red"));
});
