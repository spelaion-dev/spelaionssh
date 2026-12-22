// A server's CPU, memory and disk in the status line (src/serverFigures.ts, ADR-041, TERM-13).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { figuresLine, showsFigures } from "../src/serverFigures.ts";

const LOCALES = ["en", "es"].map((locale) => [
  locale,
  JSON.parse(readFileSync(new URL(`../src/locales/${locale}/shell.json`, import.meta.url), "utf8")),
]);
/** A text as each locale says it, with its values in place. */
const say = (locale, { key, values }) => {
  const text = key.split(".").reduce((table, part) => table[part], locale);
  return text.replace(/{{(\w+)}}/g, (_, name) => values[name] ?? assert.fail(`${key} has no ${name}`)).replaceAll("\u00a0", " ");
};
const figures = { cpuPercent: 12, memory: { usedMib: 5222, totalMib: 15872 }, diskPercent: 62 };
/** The line in English and in Spanish: its parts, and what it says when pointed at. */
const lines = (shown) =>
  LOCALES.map(([name, locale]) => {
    const line = figuresLine(shown, name);
    return line && { parts: line.parts.map((part) => say(locale, part)), title: say(locale, line.title), muted: line.muted };
  });

test("the figures read as CPU, memory and disk, and say whose word they are", () => {
  const [en, es] = lines({ state: "reading", figures });
  assert.deepEqual(en.parts, ["CPU 12 %", "Memory 5.1 of 15.5 GB", "Disk 62 %"]);
  assert.match(en.title, /as the server reports them/i);
  assert.deepEqual(es.parts, ["CPU 12 %", "Memoria 5,1 de 15,5 GB", "Disco 62 %"]);
  assert.equal(en.muted, false);
});

test("a figure the server did not give is left out, and the others shown", () => {
  const [en] = lines({ state: "reading", figures: { ...figures, cpuPercent: null } });
  assert.deepEqual(en.parts, ["Memory 5.1 of 15.5 GB", "Disk 62 %"]);
  assert.deepEqual(lines({ state: "reading", figures: { cpuPercent: 0, memory: null, diskPercent: null } })[0].parts, ["CPU 0 %"]);
});

test("nothing is shown where they are off, nor before the first figure", () => {
  assert.equal(figuresLine(null, "en"), null);
  assert.equal(figuresLine(undefined, "en"), null);
  assert.equal(figuresLine({ state: "starting" }, "en"), null);
  assert.equal(figuresLine({ state: "reading", figures: { cpuPercent: null, memory: null, diskPercent: null } }, "en"), null);
});

test("paused, the last figures are muted and say when they were read", () => {
  const at = new Date(2026, 11, 22, 14, 32).getTime() / 1000;
  const [en, es] = lines({ state: "paused", figures, at });
  assert.deepEqual(en.parts, ["CPU 12 %", "Memory 5.1 of 15.5 GB", "Disk 62 %"]);
  assert.ok(en.muted && es.muted);
  assert.match(en.title, /2:32/);
  assert.match(es.title, /14:32/);
});

test("where the server cannot say, one muted text, and why when pointed at", () => {
  const titles = new Set();
  for (const why of ["noSftp", "noProc", "noFreeSession", "noAnswer"]) {
    const [en, es] = lines({ state: "notAvailable", why });
    assert.deepEqual(en.parts, ["No CPU, memory or disk data"]);
    assert.deepEqual(es.parts, ["Sin datos de CPU, memoria ni disco"]);
    assert.ok(en.muted);
    titles.add(en.title);
  }
  assert.equal(titles.size, 4);
});

const TEAM = "C:\\repos\\infra";
test("the menu says what the core found nearest, for a server or a folder of its own layer", () => {
  const shown = { servers: [{ folder: null, id: "prod/web" }], folders: [{ team: TEAM, path: "" }], problem: null };
  const server = (folder, id) => ({ kind: "server", key: { folder, id } });
  const folder = (team, path) => ({ kind: "folder", folder: { team, path } });
  assert.equal(showsFigures(shown, server(null, "prod/web")), true);
  assert.equal(showsFigures(shown, server(TEAM, "prod/web")), false);
  assert.equal(showsFigures(shown, folder(TEAM, "")), true);
  assert.equal(showsFigures(shown, folder(null, "")), false);
});
