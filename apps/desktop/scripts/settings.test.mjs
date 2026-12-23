// The settings' logic that needs no window (src/settings.ts, src/theme.ts, SSH-48).
import assert from "node:assert/strict";
import { test } from "node:test";
import { argumentsOf, argumentsText, fieldOf, followSettings, numberRange, SETTINGS_CATEGORIES, wholeNumber, withField } from "../src/settings.ts";

// theme.ts reads the system's scheme when it loads: Node has no window.
globalThis.window = { matchMedia: () => ({ matches: false, addEventListener() {} }) };
const { themeFor } = await import("../src/theme.ts");

test("a refused setting is shown at its control", () => {
  assert.equal(fieldOf("terminal.font_size"), "fontSize");
  assert.equal(fieldOf("tabs.window_title"), "windowTitle");
  assert.equal(fieldOf("terminal.type"), "termType");
  assert.equal(fieldOf("connection.keepalive_interval"), "keepaliveInterval");
  assert.equal(fieldOf("session_log.directory"), "logDirectory");
  assert.equal(fieldOf("session_log.file_name"), "logFileName");
  assert.equal(fieldOf("connection.lock_unused_keys_after"), "lockUnusedKeysAfter");
  assert.equal(fieldOf("files.editor"), "editor");
  assert.equal(fieldOf("opening.ask_above"), "openAskAbove");
  assert.equal(fieldOf("something.else"), null);
});

test("a typed number is a whole number inside its range", () => {
  assert.deepEqual(wholeNumber(" 14 ", 6, 72), { value: 14 });
  for (const text of ["5", "73", "", "1.5", "-1", "1e2", "12a"]) {
    assert.deepEqual(wholeNumber(text, 6, 72), { problem: { min: 6, max: 72 } }, text);
  }
  const limits = { fontSizeMin: 6, fontSizeMax: 72, maxScrollback: 1000000, maxKeepaliveInterval: 3600, maxLockUnusedKeysAfter: 1440, openAskAboveMin: 1, openAskAboveMax: 500 };
  assert.deepEqual(numberRange("scrollback", limits), { min: 0, max: 1000000 });
  assert.deepEqual(numberRange("keepaliveInterval", limits), { min: 0, max: 3600 });
  assert.deepEqual(numberRange("lockUnusedKeysAfter", limits), { min: 0, max: 1440 });
  assert.deepEqual(numberRange("openAskAbove", limits), { min: 1, max: 500 });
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


test("the Settings dialog lists its categories in order, appearance first", () => {
  assert.deepEqual([...SETTINGS_CATEGORIES], ["appearance", "terminal", "scrolling", "mouse", "tabs", "connections", "files", "tools", "snippets", "keys", "values", "knownHosts", "schemes", "highlight", "shortcuts", "updates"]);
});

test("an X server's arguments are one line, split at spaces outside double quotes", () => {
  assert.deepEqual(argumentsOf(":0 -multiwindow  -clipboard"), [":0", "-multiwindow", "-clipboard"]);
  assert.deepEqual(argumentsOf('-logfile "C:/My Logs/x.log" ""'), ["-logfile", "C:/My Logs/x.log", ""]);
  assert.deepEqual(argumentsOf('-title "say \\"hi\\""'), ["-title", 'say "hi"']);
  assert.deepEqual(argumentsOf("   "), []);
  // A shell's characters are only characters: nothing reads them.
  assert.deepEqual(argumentsOf(":0 ; calc & del"), [":0", ";", "calc", "&", "del"]);
  for (const args of [[":0", "-multiwindow"], ["-logfile", "C:/My Logs/x.log", ""], ["-title", 'say "hi"']]) {
    assert.deepEqual(argumentsOf(argumentsText(args)), args);
  }
  assert.equal(fieldOf("x_server.program"), "xServerProgram");
  assert.equal(fieldOf("x_server.args"), "xServerArgs");
});

// A window follows the settings saved last, whatever order the read's reply and the events
// reach it in: they travel apart (events are script run in the page, a command's reply comes
// back over the IPC protocol), so either can arrive first.
function following() {
  const applied = [];
  let heard;
  let registered;
  const listening = new Promise((resolve) => (registered = resolve));
  let answer;
  let reads = 0;
  const stop = followSettings(
    (onHeard) => {
      heard = onHeard;
      return listening.then(() => () => (heard = undefined));
    },
    () => {
      reads += 1;
      return new Promise((resolve) => (answer = resolve));
    },
    (now) => applied.push(now.settings.theme),
  );
  return {
    applied,
    stop,
    hear: (theme) => heard?.({ settings: { theme }, problem: null }),
    register: async () => {
      registered();
      await tick();
    },
    answer: async (theme) => {
      answer(theme === null ? null : { settings: { theme }, problem: null });
      await tick();
    },
    reads: () => reads,
  };
}
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

test("a window reads the settings again once it listens, and applies them", async () => {
  const window = following();
  assert.equal(window.reads(), 0, "it reads only once it listens");
  await window.register();
  assert.equal(window.reads(), 1);
  await window.answer("dark");
  assert.deepEqual(window.applied, ["dark"]);
});

test("a read answered after a save's event does not undo it", async () => {
  // The smoke step's failure on Windows: the read took the file before the save, and its
  // reply came after the event.
  const window = following();
  await window.register();
  window.hear("dark");
  await window.answer("light");
  assert.deepEqual(window.applied, ["dark"]);
});

test("an event heard before the read starts leaves the read applied, which is as new", async () => {
  const window = following();
  window.hear("dark");
  await window.register();
  await window.answer("dark");
  assert.deepEqual(window.applied, ["dark", "dark"]);
});

test("an event after the read's reply is applied over it", async () => {
  const window = following();
  await window.register();
  await window.answer("light");
  window.hear("dark");
  assert.deepEqual(window.applied, ["light", "dark"]);
});

test("a read that failed applies nothing, and a stopped window nothing more", async () => {
  const failed = following();
  await failed.register();
  await failed.answer(null);
  assert.deepEqual(failed.applied, []);

  const stopped = following();
  await stopped.register();
  stopped.stop();
  await stopped.answer("dark");
  stopped.hear("light");
  assert.deepEqual(stopped.applied, []);
});
