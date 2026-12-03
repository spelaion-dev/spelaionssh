// The file explorer's logic (src/explorer.ts, SSH-53).
import assert from "node:assert/strict";
import { test } from "node:test";
import { dateText, joined, movedSelection, parent, parseMode, permissionsText, rowWindow, sizeText, sorted, validName, visible } from "../src/explorer.ts";

const entry = (name, kind = "file", size = 0, modified = 0, permissions = 0o644) => ({ name, readable: true, kind, size, modified, permissions, owner: null, group: null });

test("folders come first, then the column, names as people sort them and numbers by value", () => {
  const list = [entry("b10.log", "file", 5), entry("b2.log", "file", 50), entry("src", "folder"), entry("A.txt", "file", 1)];
  assert.deepEqual(sorted(list, { column: "name", descending: false }, "en").map((e) => e.name), ["src", "A.txt", "b2.log", "b10.log"]);
  assert.deepEqual(sorted(list, { column: "size", descending: true }, "en").map((e) => e.name), ["src", "b2.log", "b10.log", "A.txt"]);
});

test("hidden files are left out unless shown", () => {
  const list = [entry(".bashrc"), entry("notes")];
  assert.deepEqual(visible(list, false).map((e) => e.name), ["notes"]);
  assert.equal(visible(list, true).length, 2);
});

test("paths join and go up, and a name is never a path", () => {
  assert.equal(joined("/home/ana", "x"), "/home/ana/x");
  assert.equal(joined("/", "etc"), "/etc");
  assert.equal(parent("/home/ana/"), "/home");
  assert.equal(parent("/etc"), "/");
  assert.equal(parent("/"), "/");
  for (const bad of ["", ".", "..", "a/b"]) assert.ok(!validName(bad), bad);
  assert.ok(validName("new folder"));
});

test("permissions read as ls writes them, and octal text sets them", () => {
  assert.equal(permissionsText(0o755), "rwxr-xr-x");
  assert.equal(permissionsText(0o4755), "rwsr-xr-x");
  assert.equal(permissionsText(0o1777), "rwxrwxrwt");
  assert.equal(permissionsText(0o2644), "rw-r-Sr--");
  assert.equal(permissionsText(null), "");
  assert.equal(parseMode("755"), 0o755);
  assert.equal(parseMode("2775"), 0o2775);
  for (const bad of ["", "8", "75", "rwx", "77777"]) assert.equal(parseMode(bad), null, bad);
});

test("sizes read as people read them", () => {
  assert.equal(sizeText(512, "en"), "512 B");
  assert.equal(sizeText(1536, "en"), "1.5 KiB");
  assert.equal(sizeText(5 * 1024 ** 3, "en"), "5.0 GiB");
  assert.equal(sizeText(null, "en"), "");
});

test("a folder of 50,000 entries draws only the rows in view, and the keys move through it", () => {
  const w = rowWindow(50_000, 26, 26 * 20_000, 520);
  assert.deepEqual(w, { first: 19_992, last: 20_028 });
  assert.ok(w.last - w.first < 60, "a few dozen rows, never fifty thousand");
  assert.deepEqual(rowWindow(0, 26, 0, 500), { first: 0, last: 0 });
  assert.equal(movedSelection("End", 0, 50_000, 20), 49_999);
  assert.equal(movedSelection("PageDown", 49_990, 50_000, 20), 49_999);
  assert.equal(movedSelection("PageUp", 5, 50_000, 20), 0);
  assert.equal(movedSelection("x", 5, 10, 20), null);
});

test("dates and sizes are written in the reader's language, and nothing when the server says none", () => {
  assert.equal(dateText(null, "en"), "");
  const when = Date.UTC(2026, 11, 3, 10, 0) / 1000;
  assert.equal(dateText(when, "en"), new Intl.DateTimeFormat("en", { dateStyle: "short", timeStyle: "short" }).format(new Date(when * 1000)));
  assert.notEqual(dateText(when, "es"), dateText(when, "en"));
  assert.equal(sizeText(1536, "es"), "1,5 KiB");
  assert.equal(sizeText(1536, "en"), "1.5 KiB");
  assert.equal(sizeText(null, "en"), "");
});
