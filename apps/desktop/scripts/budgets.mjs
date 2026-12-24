#!/usr/bin/env node
// The performance budgets in the release notes (SSH-77, docs/product-spec.md PERF-1 to PERF-8).
// The release workflow measures what a runner can measure, holds each figure to its budget and
// writes one table, which goes into the notes of the release.
//
//   node scripts/budgets.mjs launch <app binary> <out.json>   PERF-1 and PERF-3 of the built app
//                      (on Windows with --show-window: it opens the app's window six times)
//   node scripts/budgets.mjs tree <out.json>                  PERF-7, the tree's filter
//   node scripts/budgets.mjs report <dist dir> <json...>      the table, on stdout
//
// PERF-4, PERF-5 and PERF-6 come from `scripts/measure.mjs --out` (SSH-181), which the release
// workflow runs on the Linux runner against testing/docker's target. PERF-8 comes from the
// core's input group test (`crates/spelaionssh-core/tests/groups.rs`, SSH-182), run there too
// with `SPELAION_PERF8_OUT` naming its file. `report` ends with an
// error when a budget it holds is missed. PERF-5 and PERF-6 are timings of a shared runner
// that draws in software: they are shown against their budget, not held to it. A budget with
// no figure from this run keeps the one measured by hand, with where and when. Under the table,
// PERF-5 and PERF-6 again with the highlighting rules off and on (`measure.mjs --highlight`).
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { performance } from "node:perf_hooks";
import { pathToFileURL } from "node:url";
import { checkSizes } from "./release.mjs";
import { measurementRefusal } from "../smoke/offscreen.mjs";

/** The line the app writes on stderr when a page is usable (src-tauri/src/startup.rs). */
export const READY_LINE = "spelaionssh: a window is usable";

export const LAUNCH_BUDGET_MS = 1500;
export const MEMORY_BUDGET_BYTES = 150_000_000;
export const FRAME_MS = 16;
/** PERF-4, per extra idle session. */
export const SESSION_MEMORY_BUDGET_BYTES = 18_000_000;
/** PERF-5: a key press to its byte, at the median and the 95th, and at the 99th. */
export const KEY_P95_MS = 5;
export const KEY_P99_MS = 20;
/** PERF-6: the longest the window may go without drawing, and another session's typing. */
export const FRAME_GAP_BUDGET_MS = 100;
export const TYPING_DURING_FLOOD_P95_MS = 20;
/** PERF-8: the last of 50 sessions against the first given the same input, at the median. */
export const MULTI_INPUT_BUDGET_MS = 10;

/** Launches timed, after one that is not: the first start of a runner warms its disk caches. */
const RUNS = 5;
/** How long the window settles before its memory is read, as phase 0 did (SSH-3). */
const SETTLE_MS = 3000;
const READINGS = 3;

/** The middle value, and the range, of a list of numbers. */
export function summarize(values) {
  if (values.length === 0) throw new Error("Nothing to summarize");
  const sorted = [...values].sort((a, b) => a - b);
  const middle = Math.floor(sorted.length / 2);
  const median = sorted.length % 2 ? sorted[middle] : (sorted[middle - 1] + sorted[middle]) / 2;
  return { n: sorted.length, median, min: sorted[0], max: sorted.at(-1) };
}

/** What each unit of `x` adds to `y`: the slope of the line nearest to the `[x, y]` points. */
function slope(points) {
  const middle = (at) => points.reduce((sum, point) => sum + point[at], 0) / points.length;
  const [x, y] = [middle(0), middle(1)];
  const spread = points.reduce((sum, point) => sum + (point[0] - x) ** 2, 0);
  return points.reduce((sum, point) => sum + (point[0] - x) * (point[1] - y), 0) / spread;
}

/**
 * PERF-4, from the readings `{ sessions, bytes }` of each start of the app: what one more session
 * adds is the slope over a start's readings, and the figure is the mean of the starts. Not the
 * last reading less the first (SSH-393): where the web engine's own memory ends up moves by some
 * 15 MB from start to start, which two readings nine sessions apart turn into 1.7 MB a session.
 */
export function perExtraSession(starts) {
  if (starts.length === 0) throw new Error("No start of the app to take PERF-4 from");
  const perStart = starts.map((readings) => {
    if (!readings.every(({ bytes }) => Number.isFinite(bytes) && bytes > 0)) throw new Error("One of PERF-4's is not a reading");
    if (new Set(readings.map(({ sessions }) => sessions)).size < 2) throw new Error("PERF-4 needs readings at two numbers of sessions");
    return slope(readings.map(({ sessions, bytes }) => [sessions, bytes]));
  });
  return { perStart, bytes: perStart.reduce((sum, bytes) => sum + bytes, 0) / perStart.length };
}

/** A process's proportional set size, from its `/proc/<pid>/smaps_rollup`, in bytes. */
export function pssBytes(smapsRollup) {
  const match = /^Pss:\s+(\d+) kB$/m.exec(smapsRollup);
  if (!match) throw new Error("No Pss line in smaps_rollup");
  return Number(match[1]) * 1024;
}

/** A process's parent, from its `/proc/<pid>/stat`, whose name may hold spaces and parentheses. */
export function parentFromStat(stat) {
  const fields = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
  return Number(fields[1]);
}

/** The process and every process below it, from `[pid, parent]` pairs. */
export function descendants(root, pairs) {
  const children = new Map();
  for (const [pid, parent] of pairs) {
    if (!children.has(parent)) children.set(parent, []);
    children.get(parent).push(pid);
  }
  const found = new Set();
  const queue = [root];
  while (queue.length) {
    const pid = queue.pop();
    if (found.has(pid)) continue;
    found.add(pid);
    queue.push(...(children.get(pid) ?? []));
  }
  return found;
}

// ---------------------------------------------------------------- memory of a running app

/**
 * The memory of the app and of its webview's processes, which are its children: on Windows the
 * private working set (Task Manager's "Memory" column), on Linux the proportional set size. The
 * same two figures as phase 0's `private` (spikes/windows/src-tauri/src/mem.rs).
 */
export function memoryOf(root) {
  if (process.platform === "win32") return windowsMemory(root);
  if (process.platform === "linux") return linuxMemory(root);
  throw new Error(`No memory reading on ${process.platform}`);
}

function windowsMemory(root) {
  const script = [
    "$p = Get-CimInstance Win32_Process | ForEach-Object { @($_.ProcessId, $_.ParentProcessId, $_.Name) }",
    "$m = Get-CimInstance Win32_PerfRawData_PerfProc_Process | ForEach-Object { @($_.IDProcess, $_.WorkingSetPrivate) }",
    "@{ processes = $p; memory = $m } | ConvertTo-Json -Compress -Depth 3",
  ].join("; ");
  const result = spawnSync("powershell", ["-NoProfile", "-NonInteractive", "-Command", script], { encoding: "utf8" });
  if (result.status !== 0) throw new Error(`Reading the processes failed: ${result.stderr}`);
  const { processes, memory } = JSON.parse(result.stdout);
  const pairs = [];
  const names = new Map();
  for (let i = 0; i < processes.length; i += 3) {
    pairs.push([processes[i], processes[i + 1]]);
    names.set(processes[i], processes[i + 2]);
  }
  const privateSet = new Map();
  for (let i = 0; i < memory.length; i += 2) privateSet.set(memory[i], Number(memory[i + 1]));
  const tree = descendants(root, pairs);
  return [...tree]
    .filter((pid) => names.has(pid))
    .map((pid) => ({ pid, name: names.get(pid), bytes: privateSet.get(pid) ?? 0 }));
}

function linuxMemory(root) {
  const pairs = [];
  for (const entry of readdirSync("/proc")) {
    if (!/^\d+$/.test(entry)) continue;
    try {
      pairs.push([Number(entry), parentFromStat(readFileSync(`/proc/${entry}/stat`, "utf8"))]);
    } catch {
      // A process that ended while the table was read.
    }
  }
  return [...descendants(root, pairs)].flatMap((pid) => {
    try {
      const name = readFileSync(`/proc/${pid}/comm`, "utf8").trim();
      return [{ pid, name, bytes: pssBytes(readFileSync(`/proc/${pid}/smaps_rollup`, "utf8")) }];
    } catch (error) {
      if (error.code === "ENOENT") return [];
      throw new Error(`The memory of process ${pid} cannot be read: ${error.message}`);
    }
  });
}

// ---------------------------------------------------------------- PERF-1 and PERF-3

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function stopTree(child) {
  if (process.platform === "win32") {
    spawnSync("taskkill", ["/pid", String(child.pid), "/T", "/F"], { stdio: "ignore" });
  } else {
    try {
      process.kill(-child.pid, "SIGKILL");
    } catch {
      // Already gone.
    }
  }
}

/** One start of the app: the time until a window is usable, and then its memory. */
async function launchOnce(binary, env, { readMemory }) {
  const started = performance.now();
  const child = spawn(binary, [], { env, stdio: ["ignore", "ignore", "pipe"], detached: process.platform !== "win32" });
  const ended = new Promise((resolve) => child.once("exit", resolve));
  let stderr = "";
  try {
    const usableMs = await new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error(`No usable window within 60 s. The app wrote:\n${stderr}`)), 60_000);
      child.stderr.setEncoding("utf8");
      child.stderr.on("data", (text) => {
        stderr += text;
        if (stderr.includes(READY_LINE)) {
          clearTimeout(timer);
          resolve(performance.now() - started);
        }
      });
      child.once("exit", (code) => {
        clearTimeout(timer);
        reject(new Error(`The app ended with ${code} before a window was usable. It wrote:\n${stderr}`));
      });
    });
    if (!readMemory) return { usableMs };
    await sleep(SETTLE_MS);
    const readings = [];
    for (let i = 0; i < READINGS; i += 1) {
      if (i) await sleep(1000);
      readings.push(memoryOf(child.pid));
    }
    const totals = readings.map((processes) => processes.reduce((sum, p) => sum + p.bytes, 0));
    const middle = readings[totals.indexOf(summarize(totals).median)] ?? readings[0];
    return { usableMs, memoryBytes: summarize(totals).median, processes: middle };
  } finally {
    stopTree(child);
    await Promise.race([ended, sleep(10_000)]);
  }
}

async function launch(binary, out) {
  const folder = mkdtempSync(join(tmpdir(), "spelaion-budgets-"));
  const env = {
    ...process.env,
    SPELAION_REPORT_STARTUP: "1",
    SPELAION_USER_DIR: join(folder, "personal"),
    // Never the AI clients' files of whoever runs this (SSH-300).
    SPELAION_MCP_CLIENTS_HOME: join(folder, "ai-clients"),
    WEBVIEW2_USER_DATA_FOLDER: join(folder, "webview2"),
  };
  try {
    await launchOnce(binary, env, { readMemory: false });
    const runs = [];
    for (let i = 0; i < RUNS; i += 1) {
      runs.push(await launchOnce(binary, env, { readMemory: true }));
      console.log(`run ${i + 1}: usable after ${runs.at(-1).usableMs.toFixed(0)} ms, ${(runs.at(-1).memoryBytes / 1e6).toFixed(1)} MB`);
    }
    const result = {
      system: systemName(),
      usableMs: summarize(runs.map((run) => run.usableMs)),
      memoryBytes: summarize(runs.map((run) => run.memoryBytes)),
      processes: runs.at(-1).processes,
    };
    writeFileSync(out, `${JSON.stringify({ launch: result }, null, 2)}\n`);
  } finally {
    // WebView2's processes may hold the folder's files a moment after the app is stopped.
    try {
      rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
    } catch (error) {
      console.log(`left ${folder}: ${error.code ?? error.message}`);
    }
  }
}

function systemName() {
  return { win32: "Windows", linux: "Linux", darwin: "macOS" }[process.platform] ?? process.platform;
}

// ---------------------------------------------------------------- PERF-7

/** 2,000 servers in folders, as `scripts/tree.test.mjs` builds them. */
export function bigListing(prod) {
  const connections = [];
  for (let i = 0; i < 2000; i += 1) {
    connections.push({
      key: { folder: null, id: `team-${i % 40}/zone-${i % 7}/srv-${i}` },
      listing: {
        kind: "server",
        name: `srv-${i}`,
        description: `server number ${i}`,
        tags: i % 5 === 0 ? ["web", "eu"] : ["db"],
        protocol: "ssh",
        host: `10.${i % 250}.${i % 13}.${i % 200}`,
        user: i % 3 === 0 ? "deploy" : "ana",
        environment: i % 10 === 0 ? prod : null,
      },
    });
  }
  return { connections, folders: [] };
}

export const TREE_FILTERS = ["srv-1", "tag:web env:prod", "number 19", "host:10.20.", "zzz", "user:deploy tag:db"];

async function tree(out) {
  const { buildTree, parseFilter, visibleRows } = await import("../src/tree.ts");
  const { PROD_NAME, typeNameIn } = await import("./texts.mjs");
  const prod = { kind: "type", id: "prod", name: PROD_NAME, tone: "red", guarded: true };
  const built = buildTree(bigListing(prod), "en", typeNameIn("en"));
  const times = [];
  for (const filter of TREE_FILTERS) {
    for (let run = 0; run < 20; run += 1) {
      const start = performance.now();
      visibleRows(built, new Set(), parseFilter(filter));
      times.push(performance.now() - start);
    }
  }
  const result = { system: systemName(), filterMs: summarize(times) };
  console.log(`filter: median ${result.filterMs.median.toFixed(2)} ms, longest ${result.filterMs.max.toFixed(2)} ms`);
  writeFileSync(out, `${JSON.stringify({ tree: result }, null, 2)}\n`);
}

// ---------------------------------------------------------------- the table

/**
 * PERF-4, PERF-5 and PERF-6 as last measured by hand (docs/product-spec.md), shown when this
 * run has no figure of its own for one. Each keeps where and when, so the notes never pass one
 * off as this release's.
 */
export const BY_HAND = {
  "PERF-4": "4.1 MB per extra session at 2,000 lines (phase 0's experiment, on a Linux laptop; SSH-113)",
  "PERF-5": "2.80 ms median, 3.83 ms 95th, 11.73 ms 99th (the app's release build on a Windows desktop, 2026-12-03; apps/desktop/measurements/windows-batched.md)",
  "PERF-6": "longest frame gap 18.2 ms; a key in another session 8.54 ms at the 95th (the same run)",
  "PERF-8": "0.33 ms median, 3.71 ms at worst (the core's test, release build, on a Windows desktop against testing/docker's target, 2026-12-09)",
};

const megabytes = (bytes) => `${(bytes / 1e6).toFixed(1)} MB`;
const seconds = (ms) => `${(ms / 1000).toFixed(2)} s`;

/** Where the misses the owner already knows about are listed (see `knownMisses`). */
export const KNOWN_MISSES_FILE = join(import.meta.dirname, "budgets-known-misses.json");

/**
 * The checked-in list of misses the owner knows about and is deciding: each names the budget,
 * where it is missed (a system, or an installer's kind for PERF-2), the work item where the
 * owner decides, and why. Such a miss is shown as missed and does not fail the release; any
 * other miss does. Anything else in the file is refused, so a typo cannot hide a miss.
 */
export function knownMisses(text) {
  const list = JSON.parse(text);
  if (!Array.isArray(list)) throw new Error("The known misses are not a list");
  return list.map((entry, index) => {
    const at = `known miss ${index + 1}`;
    if (typeof entry !== "object" || entry === null) throw new Error(`${at} is not an object`);
    const extra = Object.keys(entry).filter((key) => !["budget", "where", "item", "why"].includes(key));
    if (extra.length) throw new Error(`${at} has fields it should not: ${extra.join(", ")}`);
    if (!/^PERF-[1-8]$/.test(entry.budget ?? "")) throw new Error(`${at}: "${entry.budget}" is not a budget (PERF-1 to PERF-8)`);
    if (typeof entry.where !== "string" || !entry.where) throw new Error(`${at} does not say where it is missed`);
    if (!/^SSH-\d+$/.test(entry.item ?? "")) throw new Error(`${at} does not name the item where the owner decides (SSH-n)`);
    if (typeof entry.why !== "string" || !entry.why.trim()) throw new Error(`${at} does not say why`);
    return { budget: entry.budget, where: entry.where, item: entry.item, why: entry.why };
  });
}

/**
 * A measured budget's verdict from where it is missed. A miss in the known list is shown and
 * does not fail; any other miss fails (`failing`). A known miss that is measured and met again
 * says so, so its line can go.
 */
function judge(id, missed, measured, known) {
  const mine = known.filter((entry) => entry.budget === id);
  const knownHere = missed.map((where) => mine.find((entry) => entry.where === where)).filter(Boolean);
  const failing = missed.filter((where) => !mine.some((entry) => entry.where === where));
  const items = [...new Set(knownHere.map((entry) => entry.item))].join(", ");
  if (missed.length === 0) {
    const stale = mine.filter((entry) => measured.includes(entry.where)).map((entry) => `${entry.where} (${entry.item})`);
    return { verdict: stale.length ? `met; its known miss can go: ${stale.join(", ")}` : "met", missed, failing };
  }
  if (failing.length) return { verdict: "missed", missed, failing };
  return { verdict: `missed: known, owner deciding (${items})`, missed, failing };
}

const notMeasured = (missed = []) => ({ verdict: "not measured", missed, failing: [] });
const notByThisRun = { verdict: "not measured by this run", missed: [], failing: [] };

/** A timing of the runner: shown against its budget, never failing the release. */
const shown = (within) => ({
  verdict: within ? "within it on the runner; shown, not held" : "over it on the runner; shown, not held",
  missed: [],
  failing: [],
});

const ms = (value) => (typeof value === "number" && Number.isFinite(value) ? `${value.toFixed(2)} ms` : "n/a");

/** PERF-4 from `measure.mjs`: what each idle session adds. */
function sessionMemoryRow(app, known) {
  const row = { id: "PERF-4", what: "Memory per extra idle session", budget: "under 18 MB at 2,000 lines and 120 columns" };
  const per = app?.perSession;
  if (!per) return { ...row, figure: `by hand: ${BY_HAND["PERF-4"]}`, ...notByThisRun };
  const size = `from ${per.from} to ${per.to} sessions of ${per.columns} columns, each with its 2,000 lines kept, in ${per.starts.length} starts of the app`;
  return {
    ...row,
    figure: `${app.system} ${megabytes(per.perExtraBytes)} per extra session (${size})${per.columns === 120 ? "" : "; not at 120 columns"}`,
    ...judge("PERF-4", per.perExtraBytes >= SESSION_MEMORY_BUDGET_BYTES ? [app.system] : [], [app.system], known),
  };
}

/** PERF-5 from `measure.mjs`: real key presses with nothing else running in the window. */
function keyLatencyRow(app) {
  const row = { id: "PERF-5", what: "Key press to its byte handed to the session", budget: "median and 95th under 5 ms, 99th under 20 ms" };
  const idle = app?.latencyIdle;
  if (!idle) return { ...row, figure: `by hand: ${BY_HAND["PERF-5"]}`, ...notByThisRun };
  const keys = idle.pressToInputMs;
  if (!keys?.n) return { ...row, figure: `${app.system}: no key arrived (${idle.stopped ?? "no reason given"})`, ...notMeasured() };
  const lost = idle.lost ? `, ${idle.lost} lost` : "";
  return {
    ...row,
    figure: `${app.system} median ${ms(keys.p50)}, 95th ${ms(keys.p95)}, 99th ${ms(keys.p99)} (${keys.n} keys${lost})`,
    ...shown(keys.p50 < KEY_P95_MS && keys.p95 < KEY_P95_MS && keys.p99 < KEY_P99_MS),
  };
}

/** PERF-6 from `measure.mjs`: the frames while a flood is on screen, and typing in another
 *  session while one floods behind it. */
function floodRow(app) {
  const row = { id: "PERF-6", what: "While a session shows 100 MB of output", budget: "no 100 ms without drawing; another session's typing 95th under 20 ms" };
  const floods = app?.flood ?? [];
  const during = app?.latencyDuringFlood;
  if (!floods.length || !during) return { ...row, figure: `by hand: ${BY_HAND["PERF-6"]}`, ...notByThisRun };
  const longest = Math.max(...floods.map((flood) => flood.frameGapMs.max ?? Number.NaN));
  const over = floods.reduce((sum, flood) => sum + (flood.frameGapMs.over100ms ?? 0), 0);
  const typing = during.pressToInputMs;
  const typed = typing?.n ? `${ms(typing.p95)} at the 95th (${typing.n} keys)` : `no key arrived (${during.stopped ?? "no reason given"})`;
  return {
    ...row,
    figure: `${app.system} longest frame gap ${ms(longest)} over ${floods.length} floods (${over} over 100 ms); a key in another session ${typed}`,
    ...(typing?.n ? shown(longest < FRAME_GAP_BUDGET_MS && typing.p95 < TYPING_DURING_FLOOD_P95_MS) : notMeasured()),
  };
}

/**
 * PERF-5 and PERF-6 with the highlighting rules off and on (TERM-14), under the budgets' table:
 * two runs of `measure.mjs --highlight` that flood with the same log, so they compare with each
 * other and not with the table's own run, whose flood is plain lines. Shown, never held.
 */
function highlightLines({ off = null, on = null }) {
  const figures = (app) => (app ? [keyLatencyRow(app), floodRow(app)].map((row) => cell(row.figure)) : ["not measured", "not measured"]);
  return [
    "PERF-5 and PERF-6 with a log flooding instead of plain lines, and rules that highlight four words or numbers in each of its lines (TERM-14) off and on. Shown to compare one with the other, not held:",
    "",
    "| Highlighting rules | PERF-5 | PERF-6 |",
    "|---|---|---|",
    `| off | ${figures(off).join(" | ")} |`,
    `| on | ${figures(on).join(" | ")} |`,
    "",
  ];
}

/**
 * PERF-8 from the core's input group test: one line typed in one member of a group of 50, once
 * per round; each round's spread is from the first to the last member whose view the core
 * handed the line's echo. The median is held; the worst is shown beside it.
 */
function multiInputRow(perf8, known) {
  const row = { id: "PERF-8", what: "Multi-input to 50 sessions", budget: "each within 10 ms of the first" };
  if (!perf8) return { ...row, figure: `by hand: ${BY_HAND["PERF-8"]}`, ...notByThisRun };
  const spreads = perf8.spreadsMs ?? [];
  if (!spreads.length) return { ...row, figure: `${perf8.system}: no line measured`, ...notMeasured() };
  const { median, max, n } = summarize(spreads);
  return {
    ...row,
    figure: `${perf8.system} last of ${perf8.members} sessions ${ms(median)} after the first at the median, ${ms(max)} at worst (${n} lines, each session's echo against testing/docker's target)`,
    ...judge("PERF-8", median > MULTI_INPUT_BUDGET_MS ? [perf8.system] : [], [perf8.system], known),
  };
}

/**
 * Every budget, with its figure and its verdict. A budget that is missed fails the release,
 * unless the miss is one the owner knows about (`known`, from budgets-known-misses.json).
 */
export function budgetRows({ launches = [], tree = null, installers = [], app = null, perf8 = null, known = [] }) {
  const rows = [];
  const bySystem = (pick, format) => launches.map((l) => `${l.system} ${format(pick(l))}`).join(" · ");
  const systems = launches.map((l) => l.system);

  rows.push({
    id: "PERF-1",
    what: "Launch to a usable window",
    budget: "under 1.5 s",
    figure: launches.length ? bySystem((l) => l.usableMs.median, seconds) : null,
    ...(launches.length
      ? judge("PERF-1", launches.filter((l) => l.usableMs.median >= LAUNCH_BUDGET_MS).map((l) => l.system), systems, known)
      : notMeasured()),
  });

  const sizes = installers.length ? checkSizes(installers) : null;
  rows.push({
    id: "PERF-2",
    what: "Installer size",
    budget: "under 20 MB",
    figure: installers.length
      ? installers.map(({ name, bytes }) => `${installerKind(name)} ${megabytes(bytes)}${name.endsWith(".AppImage") ? " (carries WebKitGTK: not held)" : ""}`).join(" · ")
      : null,
    ...(sizes ? judge("PERF-2", sizes.over.map(installerKind), installers.map(({ name }) => installerKind(name)), known) : notMeasured()),
  });

  rows.push({
    id: "PERF-3",
    what: "Memory, one window and no sessions",
    budget: "under 150 MB, webview included",
    figure: launches.length ? bySystem((l) => l.memoryBytes.median, megabytes) : null,
    ...(launches.length
      ? judge("PERF-3", launches.filter((l) => l.memoryBytes.median >= MEMORY_BUDGET_BYTES).map((l) => l.system), systems, known)
      : notMeasured()),
  });

  rows.push(sessionMemoryRow(app, known), keyLatencyRow(app), floodRow(app));

  rows.push({
    id: "PERF-7",
    what: "A tree of 2,000 connections",
    budget: "filtering answers within one frame (16 ms)",
    figure: tree ? `median ${tree.filterMs.median.toFixed(2)} ms, longest ${tree.filterMs.max.toFixed(2)} ms (${tree.system})` : null,
    ...(tree ? judge("PERF-7", tree.filterMs.median >= FRAME_MS ? [tree.system] : [], [tree.system], known) : notMeasured()),
  });

  rows.push(multiInputRow(perf8, known));
  return rows;
}

/**
 * An installer's kind, as the table shows it and a known miss names it. The two macOS dmgs are
 * told apart by the Mac they are for (ADR-033), and each is held to PERF-2 on its own.
 */
function installerKind(name) {
  if (name.endsWith("-setup.exe")) return "NSIS";
  if (name.endsWith("_apple-silicon.dmg")) return "dmg (Apple Silicon)";
  if (name.endsWith("_intel.dmg")) return "dmg (Intel)";
  if (name.endsWith(".dmg")) return "dmg";
  if (name.endsWith(".deb")) return "deb";
  if (name.endsWith(".rpm")) return "rpm";
  if (name.endsWith(".AppImage")) return "AppImage";
  return name;
}

/** A text as a table's cell. */
const cell = (text) => String(text ?? "—").replaceAll("|", "\\|");

/** The section of the release notes. */
export function formatBudgets(rows, highlight = null) {
  const verdict = (row) => (row.verdict.startsWith("missed") ? `**missed**${cell(row.verdict.slice("missed".length))}` : cell(row.verdict));
  return [
    "## Performance budgets",
    "",
    "Measured by the release workflow on GitHub's runners, which are neither the mid-range laptop the budgets are for nor steady machines: a figure here tells a regression, not what a person will see. The Linux runner draws in software on a virtual display, so its timings (PERF-5, PERF-6) are shown, not held. A row marked by hand was measured on a real machine and is not this release's (docs/product-spec.md).",
    "",
    "| Budget | Target | Measured | |",
    "|---|---|---|---|",
    ...rows.map((row) => `| **${row.id}** ${cell(row.what)} | ${cell(row.budget)} | ${cell(row.figure ?? "not measured")} | ${verdict(row)} |`),
    "",
    ...(highlight ? highlightLines(highlight) : []),
  ].join("\n");
}

/**
 * What the workflow's jobs measured, from their files in any order. A run of `measure.mjs` with
 * `--highlight` says so in its file, and never stands in for the run the budgets are read from.
 */
export function gather(files) {
  const measured = { launches: [], tree: null, app: null, perf8: null, highlight: { off: null, on: null } };
  for (const data of files) {
    if (data.launch) measured.launches.push(data.launch);
    if (data.tree) measured.tree = data.tree;
    if (data.measure?.highlight) measured.highlight[data.measure.highlight] = data.measure;
    else if (data.measure) measured.app = data.measure;
    if (data.perf8) measured.perf8 = data.perf8;
  }
  measured.launches.sort((a, b) => a.system.localeCompare(b.system));
  return measured;
}

function report(dist, files) {
  const { highlight, ...measured } = gather(files.map((file) => JSON.parse(readFileSync(file, "utf8"))));
  const installers = readdirSync(dist)
    .filter((name) => !name.endsWith(".sig") && !name.endsWith(".tar.gz") && !name.endsWith(".json"))
    .map((name) => ({ name, bytes: statSync(join(dist, name)).size }));
  const known = knownMisses(readFileSync(KNOWN_MISSES_FILE, "utf8"));
  const rows = budgetRows({ ...measured, installers, known });
  process.stdout.write(formatBudgets(rows, highlight));
  const failing = rows.filter((row) => row.failing.length);
  if (failing.length) {
    throw new Error(`Budgets missed: ${failing.map((row) => `${row.id} (${row.failing.join(", ")})`).join("; ")}. A miss the owner knows about and is deciding goes in apps/desktop/scripts/budgets-known-misses.json, with its item.`);
  }
}

async function main([command, ...args]) {
  switch (command) {
    case "launch": {
      const [binary, out] = args.filter((arg) => arg !== "--show-window");
      if (!binary || !out) throw new Error("Usage: budgets.mjs launch <app binary> <out.json> [--show-window]");
      // Measured as people start it, on the screen: never on a computer in use without asking.
      const refused = measurementRefusal("This opens the app's window six times on this screen", "--show-window", args.includes("--show-window"));
      if (refused) throw new Error(refused);
      await launch(binary, out);
      return;
    }
    case "tree": {
      if (!args[0]) throw new Error("Usage: budgets.mjs tree <out.json>");
      await tree(args[0]);
      return;
    }
    case "report": {
      const [dist, ...files] = args;
      if (!dist || files.length === 0) throw new Error("Usage: budgets.mjs report <dist dir> <json...>");
      report(dist, files);
      return;
    }
    default:
      throw new Error(`Unknown command: ${command ?? "(none)"}. Commands: launch, tree, report`);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main(process.argv.slice(2)).catch((error) => {
    console.error(`::error::${error.message}`);
    process.exitCode = 1;
  });
}
