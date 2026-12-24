// The performance budgets' table and its readings (scripts/budgets.mjs, SSH-77).
import assert from "node:assert/strict";
import { test } from "node:test";
import { readFileSync } from "node:fs";
import { budgetRows, descendants, formatBudgets, gather, KNOWN_MISSES_FILE, knownMisses, parentFromStat, perExtraSession, pssBytes, summarize } from "./budgets.mjs";

const launch = (system, ms, mb) => ({
  system,
  usableMs: summarize([ms]),
  memoryBytes: summarize([mb * 1e6]),
});
const tree = (median) => ({ system: "Linux", filterMs: { n: 120, median, min: median / 2, max: median * 2 } });
const installers = [
  { name: "SpelaionSSH_0.1.0_x64-setup.exe", bytes: 5_100_000 },
  { name: "SpelaionSSH_0.1.0_apple-silicon.dmg", bytes: 9_800_000 },
  { name: "SpelaionSSH_0.1.0_intel.dmg", bytes: 10_400_000 },
  { name: "SpelaionSSH_0.1.0_amd64.deb", bytes: 8_400_000 },
  { name: "SpelaionSSH_0.1.0_amd64.AppImage", bytes: 86_000_000 },
];
const row = (rows, id) => rows.find((r) => r.id === id);
const keys = (p50, p95, p99, n = 200) => ({ n, p50, p95, p99, max: p99 * 2 });
const gaps = (max, over100ms = 0) => ({ n: 600, p50: 16.7, p95: 20, p99: 40, max, over100ms });
/** What `measure.mjs --out` writes (SSH-181). */
const measured = ({ perExtraMb = 4.2, columns = 120, idle = keys(2.8, 3.8, 11.7), longestGap = 18.2, during = keys(4, 8.5, 15) } = {}) => ({
  system: "Linux",
  perSession: { from: 5, to: 40, columns, rows: 24, lines: 9000, starts: [{}, {}, {}], perExtraBytes: perExtraMb * 1e6 },
  latencyIdle: { pressToInputMs: idle, lost: 0, stopped: null },
  flood: [{ seconds: 20, megabytesPerSecond: 5, frameGapMs: gaps(longestGap) }, { seconds: 21, megabytesPerSecond: 4.8, frameGapMs: gaps(17) }],
  latencyDuringFlood: { pressToInputMs: during, lost: 0, stopped: null, floodStillRunning: true, frameGapMs: gaps(30) },
});
const linuxMemory = { budget: "PERF-3", where: "Linux", item: "SSH-141", why: "missed on a real laptop too" };

test("a summary is the middle value and the range", () => {
  assert.deepEqual(summarize([5, 1, 3]), { n: 3, median: 3, min: 1, max: 5 });
  assert.deepEqual(summarize([4, 1, 3, 2]), { n: 4, median: 2.5, min: 1, max: 4 });
  assert.throws(() => summarize([]));
});

/** An app whose first sessions bring `warmUp` that no later one does, then `each` a session. */
const start = (each, warmUp = 60e6, off = {}) =>
  [5, 10, 15, 20].map((sessions) => ({ sessions, bytes: 590e6 + warmUp + each * sessions + (off[sessions] ?? 0) }));

test("what a session adds is the slope over the readings of a start, and the mean of the starts", () => {
  assert.deepEqual(perExtraSession([start(10e6)]), { perStart: [10e6], bytes: 10e6 });
  assert.deepEqual(perExtraSession([start(10e6), start(12e6)]), { perStart: [10e6, 12e6], bytes: 11e6 });
});

test("what the app takes once, however much, is no session's", () => {
  assert.equal(perExtraSession([start(10e6, 0)]).bytes, perExtraSession([start(10e6, 200e6)]).bytes);
});

test("a rise of 2 MB in every session is a rise of 2 MB in the figure, over readings that are off too", () => {
  const off = { 5: 9e6, 15: -6e6 };
  const [before, after] = [10e6, 12e6].map((each) => perExtraSession([start(each, 60e6, off)]).bytes);
  assert.ok(Math.abs(after - before - 2e6) < 1, `${after - before}`);
});

test("readings that give no slope are an error, never a figure that meets the budget", () => {
  assert.throws(() => perExtraSession([]), /no start/i);
  assert.throws(() => perExtraSession([[{ sessions: 5, bytes: 1 }]]), /two numbers of sessions/);
  assert.throws(() => perExtraSession([[{ sessions: 5, bytes: 1 }, { sessions: 5, bytes: 2 }]]), /two numbers of sessions/);
  assert.throws(() => perExtraSession([[{ sessions: 5, bytes: 1 }, { sessions: 10, bytes: Number.NaN }]]), /not a reading/);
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
  for (const id of ["PERF-4", "PERF-5", "PERF-6", "PERF-8"]) {
    assert.match(row(rows, id).figure, /^by hand: .*\d/, `${id} with no figure of this run keeps the one measured by hand, marked as such`);
    assert.equal(row(rows, id).verdict, "not measured by this run");
  }
  assert.ok(rows.every((r) => r.failing.length === 0));
});

test("PERF-8 measured by the release holds the median of the spreads, and shows the worst", () => {
  const perf8 = (spreadsMs) => ({ system: "Linux", members: 50, spreadsMs });
  const met = row(budgetRows({ perf8: perf8([0.4, 0.2, 9.9, 0.3, 25]) }), "PERF-8");
  assert.equal(met.verdict, "met", "a slow round alone does not miss it: the median is held");
  assert.equal(met.figure, "Linux last of 50 sessions 0.40 ms after the first at the median, 25.00 ms at worst (5 lines, each session's echo against testing/docker's target)");
  const missed = row(budgetRows({ perf8: perf8([12, 11, 0.5]) }), "PERF-8");
  assert.equal(missed.verdict, "missed");
  assert.deepEqual(missed.failing, ["Linux"]);
  const known = [{ budget: "PERF-8", where: "Linux", item: "SSH-1", why: "a test" }];
  const knownMiss = row(budgetRows({ perf8: perf8([12, 11, 0.5]), known }), "PERF-8");
  assert.match(knownMiss.verdict, /^missed: known, owner deciding \(SSH-1\)$/);
  assert.deepEqual(knownMiss.failing, []);
  assert.equal(row(budgetRows({ perf8: perf8([]) }), "PERF-8").verdict, "not measured");
});

test("PERF-4, PERF-5 and PERF-6 measured by the release are this run's figures", () => {
  const rows = budgetRows({ app: measured() });
  assert.equal(row(rows, "PERF-4").figure, "Linux 4.2 MB per extra session (from 5 to 40 sessions of 120 columns, each with its 2,000 lines kept, in 3 starts of the app)");
  assert.equal(row(rows, "PERF-4").verdict, "met");
  assert.equal(row(rows, "PERF-5").figure, "Linux median 2.80 ms, 95th 3.80 ms, 99th 11.70 ms (200 keys)");
  assert.equal(row(rows, "PERF-5").verdict, "within it on the runner; shown, not held");
  assert.equal(
    row(rows, "PERF-6").figure,
    "Linux longest frame gap 18.20 ms over 2 floods (0 over 100 ms); a key in another session 8.50 ms at the 95th (200 keys)",
  );
  assert.equal(row(rows, "PERF-6").verdict, "within it on the runner; shown, not held");
  for (const id of ["PERF-4", "PERF-5", "PERF-6"]) assert.doesNotMatch(row(rows, id).figure, /by hand/);
  assert.ok(rows.every((r) => r.failing.length === 0));
});

test("PERF-4 missed on the runner fails the release; PERF-5 and PERF-6 over budget only say so", () => {
  const rows = budgetRows({ app: measured({ perExtraMb: 18, idle: keys(6, 9, 30), longestGap: 450, during: keys(10, 25, 40) }) });
  assert.equal(row(rows, "PERF-4").verdict, "missed");
  assert.deepEqual(row(rows, "PERF-4").failing, ["Linux"], "18 MB is not under 18 MB");
  for (const id of ["PERF-5", "PERF-6"]) {
    assert.equal(row(rows, id).verdict, "over it on the runner; shown, not held");
    assert.deepEqual(row(rows, id).failing, [], `${id} is a runner's timing: it never fails the release`);
  }
  assert.match(formatBudgets(rows), /\*\*missed\*\*/);
});

test("PERF-4 missed and known to the owner does not fail", () => {
  const known = [{ budget: "PERF-4", where: "Linux", item: "SSH-999", why: "deciding" }];
  const rows = budgetRows({ app: measured({ perExtraMb: 19 }), known });
  assert.equal(row(rows, "PERF-4").verdict, "missed: known, owner deciding (SSH-999)");
  assert.deepEqual(row(rows, "PERF-4").failing, []);
});

test("a measurement not at 120 columns says so, and keys that never arrived are not a figure", () => {
  const app = measured({ columns: 132 });
  app.latencyIdle = { pressToInputMs: { n: 0 }, lost: 3, stopped: "three keys in a row did not reach the page" };
  app.latencyDuringFlood = { ...app.latencyDuringFlood, pressToInputMs: { n: 0 }, stopped: "the window lost the keyboard focus" };
  const rows = budgetRows({ app });
  assert.match(row(rows, "PERF-4").figure, /132 columns.*; not at 120 columns$/);
  assert.equal(row(rows, "PERF-5").verdict, "not measured");
  assert.match(row(rows, "PERF-5").figure, /no key arrived \(three keys in a row did not reach the page\)/);
  assert.equal(row(rows, "PERF-6").verdict, "not measured");
  assert.match(row(rows, "PERF-6").figure, /no key arrived \(the window lost the keyboard focus\)/);
  assert.ok(rows.every((r) => r.failing.length === 0));
});

test("the runs with the highlighting rules are shown under the table, and never read as the budgets' own", () => {
  const withRules = (highlight, idle) => ({ measure: { ...measured({ idle, longestGap: 450 }), highlight } });
  const files = [
    { measure: { ...measured(), highlight: null } },
    withRules("off", keys(2.9, 4, 9)),
    withRules("on", keys(6, 9, 30)),
  ];
  for (const order of [files, files.toReversed()]) {
    const { highlight, ...rest } = gather(order);
    const rows = budgetRows(rest);
    assert.equal(row(rows, "PERF-5").figure, "Linux median 2.80 ms, 95th 3.80 ms, 99th 11.70 ms (200 keys)");
    assert.ok(rows.every((r) => r.failing.length === 0));
    const plain = formatBudgets(rows);
    const text = formatBudgets(rows, highlight);
    assert.ok(text.startsWith(plain), "the budgets' table is the same with and without them");
    assert.match(text, /^\| off \| Linux median 2\.90 ms, .*\(200 keys\) \| Linux longest frame gap 450\.00 ms .* \|$/m);
    assert.match(text, /^\| on \| Linux median 6\.00 ms, 95th 9\.00 ms, 99th 30\.00 ms \(200 keys\) \| .* \|$/m);
  }
});

test("a run with the highlighting rules that left no figures is said, not filled in by hand", () => {
  const { highlight, ...rest } = gather([{ measure: { ...measured(), highlight: "off" } }]);
  assert.match(row(budgetRows(rest), "PERF-5").figure, /^by hand/, "the budgets' own run is the one without the option");
  const text = formatBudgets(budgetRows(rest), highlight);
  assert.match(text, /^\| off \| Linux median 2\.80 ms/m);
  assert.match(text, /^\| on \| not measured \| not measured \|$/m);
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

test("each macOS dmg is measured and held to PERF-2 on its own, named after its Mac", () => {
  const met = budgetRows({ installers });
  assert.match(row(met, "PERF-2").figure, /dmg \(Apple Silicon\) 9\.8 MB · dmg \(Intel\) 10\.4 MB/);
  assert.equal(row(met, "PERF-2").verdict, "met");
  const intelOver = installers.map((i) => (i.name.endsWith("_intel.dmg") ? { ...i, bytes: 20_100_000 } : i));
  const rows = budgetRows({ installers: intelOver });
  assert.deepEqual(row(rows, "PERF-2").failing, ["dmg (Intel)"], "the Intel dmg over does not hide behind the Apple Silicon one");
  assert.equal(row(rows, "PERF-2").verdict, "missed");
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
