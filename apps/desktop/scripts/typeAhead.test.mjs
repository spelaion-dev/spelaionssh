// Type-ahead in a file list (src/typeAhead.ts, FILE-2): letters typed while a list has the focus
// go to the first entry that starts with them, as in WinSCP or the system's file manager.
import assert from "node:assert/strict";
import { test } from "node:test";
import { inTextField, NO_TYPING, TYPE_AHEAD_PAUSE_MS, typeAhead, typedCharacter } from "../src/typeAhead.ts";

// Folders first, then files, as the explorer sorts them by name.
const NAMES = ["bin", "Docs", "src", "README.md", "readme.txt", "Run.sh", "setup.py", "x1", "X2"];

/** Types `keys` one after another, `gap` milliseconds apart, from the selection at `start`:
 *  where the selection is after each key (it stays when a key matches nothing). */
function typing(keys, { start = 0, gap = 100, names = NAMES } = {}) {
  let state = NO_TYPING;
  let selected = start;
  let now = 10_000;
  const where = [];
  for (const key of keys) {
    const result = typeAhead(state, key, now, names.length, (index) => names[index], selected);
    assert.notEqual(result, null, `"${key}" is taken`);
    state = result.state;
    if (result.index !== null) selected = result.index;
    where.push(names[selected]);
    now += gap;
  }
  return where;
}

test("a letter goes to the first entry that starts with it, in the list's order", () => {
  assert.deepEqual(typing(["s"]), ["src"]);
  assert.deepEqual(typing(["r"]), ["README.md"]);
  assert.deepEqual(typing(["x"], { start: 8 }), ["x1"]);
});

test("names are compared without case", () => {
  assert.deepEqual(typing(["d"]), ["Docs"]);
  assert.deepEqual(typing(["R"]), ["README.md"]);
  assert.deepEqual(typing(["R", "E", "a", "D", "m", "E", "."]).at(-1), "README.md");
});

test("characters typed quickly build a prefix", () => {
  assert.deepEqual(typing(["r", "u"]), ["README.md", "Run.sh"]);
  assert.deepEqual(typing(["s", "e"]), ["src", "setup.py"]);
  assert.deepEqual(typing(["r", "e", "a", "d", "m", "e", ".", "t"]).at(-1), "readme.txt");
});

test("a longer prefix keeps the selected entry while it still matches", () => {
  assert.deepEqual(typing(["r", "e", "a"]), ["README.md", "README.md", "README.md"]);
});

test("after the pause a character starts a new prefix", () => {
  const gap = TYPE_AHEAD_PAUSE_MS + 1;
  assert.deepEqual(typing(["r", "u"], { gap }), ["README.md", "README.md"]);
  assert.deepEqual(typing(["s", "b"], { gap }), ["src", "bin"]);
  // At the pause exactly, it still adds to the prefix.
  assert.deepEqual(typing(["r", "u"], { gap: TYPE_AHEAD_PAUSE_MS }), ["README.md", "Run.sh"]);
});

test("the same letter again after the pause goes to the next entry with it, around the end", () => {
  const gap = TYPE_AHEAD_PAUSE_MS + 1;
  assert.deepEqual(typing(["r", "r", "r", "r"], { gap }), ["README.md", "readme.txt", "Run.sh", "README.md"]);
  assert.deepEqual(typing(["x", "x", "x"], { gap }), ["x1", "X2", "x1"]);
  // The only entry with the letter stays selected.
  assert.deepEqual(typing(["b", "b"], { gap }), ["bin", "bin"]);
});

test("the same letter typed quickly also goes to the next, when no name starts with it repeated", () => {
  assert.deepEqual(typing(["r", "r", "r"]), ["README.md", "readme.txt", "Run.sh"]);
  // A name that starts with it repeated is a prefix like any other.
  const names = ["sa", "sb", "ssh", "sz"];
  assert.deepEqual(typing(["s", "s"], { names }), ["sa", "ssh"]);
});

test("a first letter goes to the first entry even when the selection already has that letter", () => {
  // The list opens with its first row selected: "r" goes to the first r, which it may be.
  assert.deepEqual(typing(["r"], { start: 3 }), ["README.md"]);
  assert.deepEqual(typing(["r"], { start: 5 }), ["README.md"]);
  assert.deepEqual(typing(["b"], { start: 0 }), ["bin"]);
});

test("no match leaves the selection where it was", () => {
  assert.deepEqual(typing(["q"], { start: 2 }), ["src"]);
  assert.deepEqual(typing(["r", "z"]), ["README.md", "README.md"]);
  // And what follows within the pause still adds to the prefix that matched nothing.
  assert.deepEqual(typing(["r", "z", "e"]), ["README.md", "README.md", "README.md"]);
  // An empty list.
  const result = typeAhead(NO_TYPING, "a", 0, 0, () => "", 0);
  assert.equal(result?.index, null);
});

test("a space starting a prefix is not taken, one inside a prefix is", () => {
  assert.equal(typeAhead(NO_TYPING, " ", 0, NAMES.length, (index) => NAMES[index], 0), null);
  const names = ["my file", "my-file", "myfile"];
  assert.deepEqual(typing(["m", "y", " "], { names }), ["my file", "my file", "my file"]);
  assert.deepEqual(typing(["m", "y", "-"], { names }), ["my file", "my file", "my-file"]);
});

const key = (fields) => ({
  key: "a",
  ctrlKey: false,
  altKey: false,
  metaKey: false,
  isComposing: false,
  altGraph: false,
  target: { tagName: "DIV", isContentEditable: false },
  ...fields,
});

test("a character is one printable key, Shift allowed", () => {
  assert.equal(typedCharacter(key({})), "a");
  assert.equal(typedCharacter(key({ key: "X" })), "X");
  assert.equal(typedCharacter(key({ key: "ñ" })), "ñ");
  assert.equal(typedCharacter(key({ key: "." })), ".");
  assert.equal(typedCharacter(key({ key: "😀" })), "😀");
});

test("named keys are not characters: the list's own keys keep working", () => {
  for (const named of ["Enter", "Backspace", "Delete", "F2", "F4", "F5", "ArrowDown", "Home", "End", "PageUp", "Tab", "Escape", "ContextMenu", "Dead", "Shift", "Unidentified"]) {
    assert.equal(typedCharacter(key({ key: named })), null, named);
  }
});

test("Ctrl, Cmd and Alt keys are shortcuts, but AltGr makes a character", () => {
  assert.equal(typedCharacter(key({ key: "n", ctrlKey: true })), null);
  assert.equal(typedCharacter(key({ key: ".", ctrlKey: true })), null);
  assert.equal(typedCharacter(key({ key: "a", metaKey: true })), null);
  assert.equal(typedCharacter(key({ key: "a", altKey: true })), null);
  // AltGr on Windows sets Ctrl and Alt too.
  assert.equal(typedCharacter(key({ key: "@", ctrlKey: true, altKey: true, altGraph: true })), "@");
  assert.equal(typedCharacter(key({ key: "@", ctrlKey: true, altKey: true, altGraph: true, metaKey: true })), null);
});

test("never in a text field, nor while an input method composes", () => {
  for (const tagName of ["INPUT", "TEXTAREA", "SELECT", "input", "textarea"]) {
    assert.equal(inTextField({ tagName }), true, tagName);
    assert.equal(typedCharacter(key({ target: { tagName } })), null, tagName);
  }
  // A terminal's input is a text area; something editable is a field too.
  assert.equal(typedCharacter(key({ target: { tagName: "TEXTAREA", className: "xterm-helper-textarea" } })), null);
  assert.equal(typedCharacter(key({ target: { tagName: "DIV", isContentEditable: true } })), null);
  assert.equal(typedCharacter(key({ isComposing: true })), null);
  // The list itself, or no element at all, is not a field.
  assert.equal(inTextField({ tagName: "DIV", isContentEditable: false }), false);
  assert.equal(inTextField(null), false);
});
