// The performance budgets' table and its readings (scripts/budgets.mjs, SSH-77).
import assert from "node:assert/strict";
import { test } from "node:test";
import { budgetRows, descendants, formatBudgets, parentFromStat, pssBytes, summarize } from "./budgets.mjs";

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
  assert.ok(rows.every((r) => r.verdict !== "missed"));
});

test("a budget missed is said, and names where", () => {
  const rows = budgetRows({
    launches: [launch("Linux", 1600, 120), launch("Windows", 800, 151)],
    tree: tree(17),
    installers: [{ name: "SpelaionSSH_0.1.0_x64-setup.exe", bytes: 21_000_000 }],
  });
  assert.deepEqual(row(rows, "PERF-1").missed, ["Linux"]);
  assert.deepEqual(row(rows, "PERF-2").missed, ["SpelaionSSH_0.1.0_x64-setup.exe"]);
  assert.deepEqual(row(rows, "PERF-3").missed, ["Windows"]);
  assert.deepEqual(row(rows, "PERF-7").missed, ["Linux"]);
  for (const id of ["PERF-1", "PERF-2", "PERF-3", "PERF-7"]) assert.equal(row(rows, id).verdict, "missed");
  assert.match(formatBudgets(rows), /\| \*\*missed\*\* \|/);
});

test("PERF-3 on Linux is reported, not held, until the owner decides it (SSH-141)", () => {
  const rows = budgetRows({ launches: [launch("Linux", 900, 305), launch("Windows", 800, 90)], tree: tree(2), installers });
  assert.equal(row(rows, "PERF-3").verdict, "met where held; over on Linux, reported (SSH-141)");
  assert.deepEqual(row(rows, "PERF-3").missed, []);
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
