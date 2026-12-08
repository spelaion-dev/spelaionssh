// Copy and paste's logic that needs no window (src/paste.ts, SSH-24).
import assert from "node:assert/strict";
import { test } from "node:test";
import { asksBeforePasting, copiesOnKey, PREVIEW_LINE_MAX, PREVIEW_LINES, pastePreview, platformOf, searchesOnKey } from "../src/paste.ts";

test("a paste with a line break asks first, one line does not", () => {
  assert.equal(asksBeforePasting("ls -la"), false);
  assert.equal(asksBeforePasting("ls\nrm -rf /tmp/x"), true);
  assert.equal(asksBeforePasting("one line\n"), true, "a trailing line break runs it");
  assert.equal(asksBeforePasting("a\r\nb"), true);
});

test("the question shows the lines, cut and counted", () => {
  assert.deepEqual(pastePreview("a\r\nb\n"), { lines: ["a", "b"], count: 2, more: 0 });
  const many = Array.from({ length: 30 }, (_, i) => `line ${i}`).join("\n");
  const preview = pastePreview(many);
  assert.equal(preview.lines.length, PREVIEW_LINES);
  assert.equal(preview.count, 30);
  assert.equal(preview.more, 30 - PREVIEW_LINES);
  const long = pastePreview("x".repeat(5000) + "\ny");
  assert.equal([...long.lines[0]].length, PREVIEW_LINE_MAX);
  assert.ok(long.lines[0].endsWith("…"));
});

test("the keys that copy follow each system", () => {
  const key = (k, mods = {}) => ({ key: k, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods });
  assert.equal(copiesOnKey(key("c", { ctrlKey: true }), "windows", true), true, "Ctrl+C with a selection copies");
  assert.equal(copiesOnKey(key("c", { ctrlKey: true }), "windows", false), false, "without one it is ^C");
  assert.equal(copiesOnKey(key("C", { ctrlKey: true, shiftKey: true }), "windows", false), true);
  assert.equal(copiesOnKey(key("c", { ctrlKey: true }), "linux", true), false, "Ctrl+C is always ^C on Linux");
  assert.equal(copiesOnKey(key("C", { ctrlKey: true, shiftKey: true }), "linux", true), true);
  assert.equal(copiesOnKey(key("c", { metaKey: true }), "macos", true), true);
  assert.equal(copiesOnKey(key("c", { ctrlKey: true, altKey: true }), "windows", true), false, "AltGr is not a shortcut");
  assert.equal(platformOf("Mozilla/5.0 (Windows NT 10.0; Win64; x64)"), "windows");
  assert.equal(platformOf("Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)"), "macos");
  assert.equal(platformOf("Mozilla/5.0 (X11; Linux x86_64)"), "linux");
});

test("the search opens on Ctrl+Shift+F (⌘F on macOS); Ctrl+F alone stays the terminal's", () => {
  const key = (k, mods = {}) => ({ key: k, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, ...mods });
  assert.ok(searchesOnKey(key("F", { ctrlKey: true, shiftKey: true }), "windows"));
  assert.ok(searchesOnKey(key("f", { ctrlKey: true, shiftKey: true }), "linux"));
  assert.ok(!searchesOnKey(key("f", { ctrlKey: true }), "windows"), "Ctrl+F is the shell's");
  assert.ok(searchesOnKey(key("f", { metaKey: true }), "macos"));
  assert.ok(!searchesOnKey(key("f", { ctrlKey: true, shiftKey: true, altKey: true }), "windows"));
});
