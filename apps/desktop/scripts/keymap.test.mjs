// The commands and their keys (SSH-47): written as the configuration checks them, the person's
// own over the defaults, collisions, what a terminal keeps, and every command in both languages.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { bindings, COMMANDS, commandFor, conflictOf, filtered, fixedKeys, isShellKey, isShortcut, keysOf, keysText, needsTab, overridesWith, RESERVED } from "../src/keymap.ts";

const press = (key, mods = {}) => ({ ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, key, ...mods });

test("a key press is written as the settings write it, modifiers in order, letters upper case", () => {
  assert.equal(keysOf(press("p", { ctrlKey: true, shiftKey: true })), "Ctrl+Shift+P");
  assert.equal(keysOf(press("b", { metaKey: true })), "Ctrl+B", "Cmd is Ctrl");
  assert.equal(keysOf(press(" ", { ctrlKey: true })), "Ctrl+Space");
  assert.equal(keysOf(press("F11")), "F11");
  assert.equal(keysOf(press("Shift", { shiftKey: true })), null, "a modifier alone");
  assert.equal(keysOf(press("MediaPlayPause")), null);
  assert.equal(keysText("Ctrl+Shift+P", true), "⌘Shift+P");
});

test("a shortcut has Ctrl or Alt, or is a function key, and its parts once", () => {
  for (const good of ["", "Ctrl+Shift+P", "Ctrl+,", "F11", "Alt+F4", "Ctrl++", "Shift+F10"]) assert.ok(isShortcut(good), good);
  for (const bad of ["P", "Shift+P", "Ctrl+Ctrl+P", "Cmd+P", "Ctrl+Foo", "Super+P"]) assert.ok(!isShortcut(bad), bad);
  for (const command of COMMANDS) assert.ok(isShortcut(command.keys), command.id);
});

test("the person's keys replace the defaults, a bad one is ignored, and only differences are saved", () => {
  const current = bindings({ toggle_side_panel: "Ctrl+Shift+B", full_screen: "", open_settings: "B" });
  assert.equal(current.get("toggle_side_panel"), "Ctrl+Shift+B");
  assert.equal(current.get("full_screen"), "", "taken away");
  assert.equal(current.get("open_settings"), "Ctrl+,", "not a shortcut: the default stays");
  assert.equal(commandFor("Ctrl+Shift+B", current), "toggle_side_panel");
  assert.equal(commandFor("Ctrl+B", current), null);
  assert.deepEqual(overridesWith(current, "command_palette", "Ctrl+Shift+P"), { toggle_side_panel: "Ctrl+Shift+B", full_screen: "" });
  assert.deepEqual(overridesWith(bindings({}), "close_tab", "Ctrl+W"), {}, "a default is not written");
});

test("two commands never share keys, and the panes' and windows' keys are taken", () => {
  const current = bindings({});
  assert.equal(conflictOf("full_screen", "Ctrl+B", current), "toggle_side_panel");
  assert.equal(conflictOf("toggle_side_panel", "Ctrl+B", current), null, "its own keys");
  for (const keys of RESERVED) assert.equal(conflictOf("full_screen", keys, current), "reserved", keys);
  assert.equal(conflictOf("full_screen", "", current), null);
  const defaults = COMMANDS.map((command) => command.keys).filter((keys) => keys !== "");
  assert.equal(new Set(defaults).size, defaults.length, "no two defaults are the same");
  assert.ok(defaults.every((keys) => !RESERVED.includes(keys)));
});

test("a new window and moving to one are commands with their keys, which the person can change", () => {
  const current = bindings({});
  assert.equal(current.get("new_window"), "Ctrl+Shift+N");
  assert.equal(current.get("move_to_new_window"), "Ctrl+Shift+M");
  assert.equal(commandFor("Ctrl+Shift+N", current), "new_window");
  assert.equal(commandFor("Ctrl+Shift+M", current), "move_to_new_window");
  assert.ok(!needsTab("new_window"), "a window opens with no tab");
  assert.ok(needsTab("move_to_new_window"), "it moves the tab in front");
  assert.ok(!RESERVED.includes("Ctrl+Shift+N") && !RESERVED.includes("Ctrl+Shift+M"), "not reserved any more");
  assert.ok(!isShellKey("Ctrl+Shift+N") && !isShellKey("Ctrl+Shift+M"), "they act in a focused terminal too");
  // Changed, as `[shortcuts]` keeps them across a restart; the old keys then run nothing.
  const changed = bindings({ new_window: "Ctrl+Alt+N", move_to_new_window: "" });
  assert.equal(commandFor("Ctrl+Alt+N", changed), "new_window");
  assert.equal(commandFor("Ctrl+Shift+N", changed), null);
  assert.equal(changed.get("move_to_new_window"), "", "taken away");
  assert.deepEqual(overridesWith(current, "new_window", "Ctrl+Alt+N"), { new_window: "Ctrl+Alt+N" });
  assert.equal(conflictOf("full_screen", "Ctrl+Shift+N", current), "new_window");
});

test("the scrollback search is in the palette with the terminal's own keys, which no command takes", () => {
  assert.ok(COMMANDS.some((command) => command.id === "search_scrollback"));
  assert.ok(needsTab("search_scrollback"), "it searches the tab in front");
  assert.equal(fixedKeys("search_scrollback", false), "Ctrl+Shift+F");
  assert.equal(keysText(fixedKeys("search_scrollback", true), true), "⌘F", "⌘F on macOS");
  assert.equal(conflictOf("full_screen", "Ctrl+Shift+F", bindings({})), "reserved");
});

test("a focused terminal keeps what a shell reads; Ctrl+Shift, function keys and Ctrl+, are the app's", () => {
  for (const shell of ["Ctrl+C", "Ctrl+R", "Ctrl+W", "Ctrl+B", "Ctrl+]", "Ctrl+_", "Ctrl+PageDown", "Ctrl+ArrowLeft", "Alt+B", "Alt+F"]) assert.ok(isShellKey(shell), shell);
  for (const app of ["Ctrl+Shift+P", "F11", "Ctrl+,", "Ctrl+Shift+C", "Alt+F4"]) assert.ok(!isShellKey(app), app);
});

test("every command has a title in English and Spanish, and the palette finds it by words", () => {
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const command of COMMANDS) assert.ok(texts[`palette.commands.${command.id}`], `${locale}: ${command.id}`);
    for (const key of ["title", "search", "none", "shortcut", "noShortcut", "fixed"]) assert.ok(texts[`palette.${key}`], `${locale}: palette.${key}`);
  }
  const titles = { toggle_side_panel: "Hide or show the side panel", full_screen: "Full screen" };
  const found = filtered("side PANEL", (id) => titles[id] ?? id);
  assert.deepEqual(found.map((command) => command.id), ["toggle_side_panel"]);
  assert.equal(filtered("", (id) => id).length, COMMANDS.length);
});
