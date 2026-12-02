// The settings' logic that needs no window (src/settings.ts, src/theme.ts, SSH-48).
import assert from "node:assert/strict";
import { test } from "node:test";
import { NO_TABS, opened, openedSettings } from "../src/connections.ts";
import { fieldOf, numberRange, wholeNumber, withField } from "../src/settings.ts";

// theme.ts reads the system's scheme when it loads: Node has no window.
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }) };
const { themeFor } = await import("../src/theme.ts");

test("a refused setting is shown at its control", () => {
  assert.equal(fieldOf("terminal.font_size"), "fontSize");
  assert.equal(fieldOf("tabs.window_title"), "windowTitle");
  assert.equal(fieldOf("terminal.type"), "termType");
  assert.equal(fieldOf("connection.keepalive_interval"), "keepaliveInterval");
  assert.equal(fieldOf("something.else"), null);
});

test("a typed number is a whole number inside its range", () => {
  assert.deepEqual(wholeNumber(" 14 ", 6, 72), { value: 14 });
  for (const text of ["5", "73", "", "1.5", "-1", "1e2", "12a"]) {
    assert.deepEqual(wholeNumber(text, 6, 72), { problem: { min: 6, max: 72 } }, text);
  }
  const limits = { fontSizeMin: 6, fontSizeMax: 72, maxScrollback: 1000000, maxKeepaliveInterval: 3600 };
  assert.deepEqual(numberRange("scrollback", limits), { min: 0, max: 1000000 });
  assert.deepEqual(numberRange("keepaliveInterval", limits), { min: 0, max: 3600 });
});

test("one field changes, the rest stays", () => {
  const before = { theme: "system", fontSize: 13 };
  assert.deepEqual(withField(before, "theme", "dark"), { theme: "dark", fontSize: 13 });
  assert.deepEqual(before, { theme: "system", fontSize: 13 });
});

test("the theme follows the system unless one is chosen", () => {
  assert.equal(themeFor("system", true), "dark");
  assert.equal(themeFor("system", false), "light");
  assert.equal(themeFor("light", true), "light");
  assert.equal(themeFor("dark", false), "dark");
});

test("the settings open in one tab, made active again when they are opened again", () => {
  let tabs = openedSettings(NO_TABS, 1);
  tabs = opened(tabs, { key: { folder: null, id: "a" }, listing: { kind: "server", name: "A", description: null, protocol: "ssh", host: "h" } }, 2);
  assert.equal(tabs.active, 2);
  tabs = openedSettings(tabs, 3);
  assert.deepEqual(tabs.tabs.map((t) => t.kind), ["settings", "connection"]);
  assert.equal(tabs.active, 1);
});
