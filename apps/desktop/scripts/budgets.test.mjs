// The performance budgets' table and its readings (scripts/budgets.mjs, SSH-77).
import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import { budgetRows, descendants, formatBudgets, KNOWN_MISSES_FILE, knownMisses, parentFromStat, pssBytes, summarize } from "./budgets.mjs";

const launch = (system, ms, mb) => ({
  system,
  usableMs: summarize([ms]),
  memoryBytes: summarize([mb * 1e6]),
});
const tree = (median) => ({ system: "Linux", filterMs: { n: 120, median, min: median / 2, max: median * 2 } });
const installers = [
  { name: "SpelaionSSH_0.1.0_x64-setup.exe", bytes: 5_100_000 },
  { name: "SpelaionSSH_0.1.0_universal.dmg", bytes: 14_600_000 },
  { name: "SpelaionSSH_0.1.0_amd64.deb", bytes: 8_400_000 },
  { name: "SpelaionSSH_0.1.0_amd64.AppImage", bytes: 86_000_000 },
];
const row = (rows, id) => rows.find((r) => r.id === id);
const linuxMemory = { budget: "PERF-3", where: "Linux", item: "SSH-141", why: "missed on a real laptop too" };

test("a summary is the middle value and the range", () => {
  assert.deepEqual(summarize([5, 1, 3]), { n: 3, median: 3, min: 1, max: 5 });
  assert.deepEqual(summarize([4, 1, 3, 2]), { n: 4, median: 2.5, min: 1, max: 4 });
  assert.throws(() => summarize([]));
});

test("memory and parents are read from what Linux writes in /proc", () => {
  const rollup = "55d0-7ffd ---p 00000000 00:00 0 [rollup]\nRss:   204800 kB\nPss:   150016 kB\nPss_Anon:  90000 kB\n";
  assert.equal(pssBytes(rollup), 150016 * 1024, "Pss, not Pss_Anon or Rss");
  assert.throws(() => pssBytes("Rss: 1 kB\n"));
  assert.equal(parentFromStat("4242 (WebKitWebProcess) S 4200 4200 4200 0 -1"), 4200);
  assert.equal(parentFromStat("77 (a (strange) name) R 12 77 77 0 -1"), 12, "a name with spaces and parentheses");
});

test("the app's processes are it and everything below it", () => {
  const pairs = [[10, 1], [11, 10], [12, 11], [13, 10], [20, 1], [21, 20]];
  assert.deepEqual([...descendants(10, pairs)].sort(), [10, 11, 12, 13]);
  assert.deepEqual([...descendants(99, pairs)], [99]);
  assert.deepEqual([...descendants(1, [[1, 1], [2, 1]])].sort(), [1, 2], "a loop ends");
});

test("every budget has a row, and what is not measured here says why", () => {
  const rows = budgetRows({ launches: [launch("Linux", 900, 120), launch("Windows", 800, 90)], tree: tree(2), installers });
  assert.deepEqual(rows.map((r) => r.id), ["PERF-1", "PERF-2", "PERF-3", "PERF-4", "PERF-5", "PERF-6", "PERF-7", "PERF-8"]);
  for (const r of rows) assert.ok(r.figure, `${r.id} has a figure`);
  assert.equal(row(rows, "PERF-1").verdict, "met");
  assert.equal(row(rows, "PERF-1").figure, "Linux 0.90 s · Windows 0.80 s");
  assert.equal(row(rows, "PERF-2").verdict, "met");
  assert.match(row(rows, "PERF-2").figure, /AppImage 86\.0 MB \(carries WebKitGTK: not held\)/);
  assert.equal(row(rows, "PERF-3").verdict, "met");
  assert.equal(row(rows, "PERF-7").verdict, "met");
  for (const id of ["PERF-4", "PERF-5", "PERF-6"]) {
    assert.match(row(rows, id).figure, /^by hand: .*\d/, `${id} keeps the figure measured by hand, marked as such`);
    assert.equal(row(rows, id).verdict, "not measured by the release yet");
  }
  assert.equal(row(rows, "PERF-8").verdict, "not built");
  assert.match(row(rows, "PERF-8").figure, /SSH-182/);
  assert.ok(rows.every((r) => r.failing.length === 0));
});

test("a budget missed is said, names where, and fails", () => {
  const rows = budgetRows({
    launches: [launch("Linux", 1600, 120), launch("Windows", 800, 151)],
    tree: tree(17),
    installers: [{ name: "SpelaionSSH_0.1.0_x64-setup.exe", bytes: 21_000_000 }],
  });
  assert.deepEqual(row(rows, "PERF-1").failing, ["Linux"]);
  assert.deepEqual(row(rows, "PERF-2").failing, ["NSIS"], "an installer by its kind, whatever its version");
  assert.deepEqual(row(rows, "PERF-3").failing, ["Windows"]);
  assert.deepEqual(row(rows, "PERF-7").failing, ["Linux"]);
  for (const id of ["PERF-1", "PERF-2", "PERF-3", "PERF-7"]) assert.equal(row(rows, id).verdict, "missed");
  assert.match(formatBudgets(rows), /\| \*\*missed\*\* \|/);
});

test("a miss the owner knows about is shown as missed and does not fail", () => {
  const rows = budgetRows({ launches: [launch("Linux", 900, 305), launch("Windows", 800, 90)], tree: tree(2), installers, known: [linuxMemory] });
  const perf3 = row(rows, "PERF-3");
  assert.equal(perf3.verdict, "missed: known, owner deciding (SSH-141)");
  assert.deepEqual(perf3.missed, ["Linux"]);
  assert.deepEqual(perf3.failing, []);
  assert.match(formatBudgets(rows), /\| \*\*missed\*\*: known, owner deciding \(SSH-141\) \|/);
});

test("a known miss covers only its budget and its place", () => {
  const rows = budgetRows({ launches: [launch("Linux", 1600, 305), launch("Windows", 800, 160)], tree: tree(2), installers, known: [linuxMemory] });
  assert.deepEqual(row(rows, "PERF-3").failing, ["Windows"], "Windows over is a new miss");
  assert.equal(row(rows, "PERF-3").verdict, "missed");
  assert.deepEqual(row(rows, "PERF-1").failing, ["Linux"], "PERF-3's known miss does not cover PERF-1");
});

test("a known miss met again says its line can go", () => {
  const rows = budgetRows({ launches: [launch("Linux", 900, 140)], tree: tree(2), installers, known: [linuxMemory] });
  assert.equal(row(rows, "PERF-3").verdict, "met; its known miss can go: Linux (SSH-141)");
  assert.deepEqual(row(rows, "PERF-3").failing, []);
  const windowsOnly = budgetRows({ launches: [launch("Windows", 800, 90)], tree: tree(2), installers, known: [linuxMemory] });
  assert.equal(row(windowsOnly, "PERF-3").verdict, "met", "Linux not measured says nothing about its miss");
});

test("the list of known misses is checked, so a typo cannot hide a miss", () => {
  assert.deepEqual(knownMisses(JSON.stringify([linuxMemory])), [linuxMemory]);
  assert.throws(() => knownMisses("{}"), /not a list/);
  assert.throws(() => knownMisses(JSON.stringify([{ ...linuxMemory, budget: "PERF-9" }])), /not a budget/);
  assert.throws(() => knownMisses(JSON.stringify([{ ...linuxMemory, budget: "perf-3" }])), /not a budget/);
  assert.throws(() => knownMisses(JSON.stringify([{ ...linuxMemory, where: "" }])), /where/);
  assert.throws(() => knownMisses(JSON.stringify([{ ...linuxMemory, item: "141" }])), /SSH-n/);
  assert.throws(() => knownMisses(JSON.stringify([{ ...linuxMemory, why: " " }])), /why/);
  assert.throws(() => knownMisses(JSON.stringify([{ ...linuxMemory, held: false }])), /held/);
});

test("the checked-in known misses are valid, and PERF-3 on Linux waits on SSH-141", () => {
  const known = knownMisses(readFileSync(KNOWN_MISSES_FILE, "utf8"));
  assert.ok(known.some((entry) => entry.budget === "PERF-3" && entry.where === "Linux" && entry.item === "SSH-141"));
});

test("a budget with nothing measured is not met", () => {
  const rows = budgetRows({});
  for (const id of ["PERF-1", "PERF-2", "PERF-3", "PERF-7"]) assert.equal(row(rows, id).verdict, "not measured");
  assert.doesNotMatch(formatBudgets(rows), /\| met \|/);
});

test("the table is one row per budget, safe in markdown", () => {
  const rows = budgetRows({ launches: [launch("Windows", 800, 90)], tree: tree(2), installers });
  const table = formatBudgets(rows);
  assert.match(table, /^## Performance budgets\n/);
  const lines = table.split("\n").filter((line) => line.startsWith("| **PERF-"));
  assert.equal(lines.length, 8);
  for (const line of lines) assert.equal(line.replaceAll("\\|", "").split("|").length, 6, line);
});
