#!/usr/bin/env node
// The performance budgets in the release notes (SSH-77, docs/product-spec.md PERF-1 to PERF-8).
// The release workflow measures what a runner can measure, holds each figure to its budget and
// writes one table, which goes into the notes of the release.
//
//   node scripts/budgets.mjs launch <app binary> <out.json>   PERF-1 and PERF-3 of the built app
//   node scripts/budgets.mjs tree <out.json>                  PERF-7, the tree's filter
//   node scripts/budgets.mjs report <dist dir> <json...>      the table, on stdout
//
// `report` ends with an error when a budget it holds is missed. What a runner cannot measure
// (PERF-4, PERF-5 and PERF-6 need a server and real key presses; PERF-8 has nothing to measure
// yet) keeps the figure measured by hand, with where and when, until it is measured here.
import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { performance } from "node:perf_hooks";
import { pathToFileURL } from "node:url";
import { checkSizes } from "./release.mjs";

/** The line the app writes on stderr when a page is usable (src-tauri/src/startup.rs). */
export const READY_LINE = "spelaionssh: a window is usable";

export const LAUNCH_BUDGET_MS = 1500;
export const MEMORY_BUDGET_BYTES = 150_000_000;
export const FRAME_MS = 16;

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
function memoryOf(root) {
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
  const prod = { kind: "type", id: "prod", name: "Production", tone: "red", guarded: true };
  const built = buildTree(bigListing(prod), "en");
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
 * What a runner does not measure yet, as last measured by hand (docs/product-spec.md). Each
 * keeps where and when, so the notes never pass one off as this release's.
 */
export const BY_HAND = {
  "PERF-4": "4.1 MB per extra session at 2,000 lines (phase 0's experiment, on a Linux laptop; SSH-113)",
  "PERF-5": "2.80 ms median, 3.83 ms 95th, 11.73 ms 99th (the app's release build on a Windows desktop, 2026-12-03; apps/desktop/measurements/windows-batched.md)",
  "PERF-6": "longest frame gap 18.2 ms; a key in another session 8.54 ms at the 95th (the same run)",
};

const megabytes = (bytes) => `${(bytes / 1e6).toFixed(1)} MB`;
const seconds = (ms) => `${(ms / 1000).toFixed(2)} s`;

/**
 * Every budget, with its figure and whether it is met. `held` budgets make the release fail when
 * missed; the others are reported. PERF-3 on Linux is reported only: it is missed on a real
 * laptop too, and whether it changes there is the owner's to decide (SSH-141).
 */
export function budgetRows({ launches = [], tree = null, installers = [] }) {
  const rows = [];
  const bySystem = (pick, format) => launches.map((l) => `${l.system} ${format(pick(l))}`).join(" · ");

  const launchMissed = launches.filter((l) => l.usableMs.median >= LAUNCH_BUDGET_MS).map((l) => l.system);
  rows.push({
    id: "PERF-1",
    what: "Launch to a usable window",
    budget: "under 1.5 s",
    figure: launches.length ? bySystem((l) => l.usableMs.median, seconds) : null,
    verdict: !launches.length ? "not measured" : launchMissed.length ? "missed" : "met",
    missed: launchMissed,
  });

  const sizes = installers.length ? checkSizes(installers) : null;
  rows.push({
    id: "PERF-2",
    what: "Installer size",
    budget: "under 20 MB",
    figure: installers.length
      ? installers.map(({ name, bytes }) => `${installerKind(name)} ${megabytes(bytes)}${name.endsWith(".AppImage") ? " (carries WebKitGTK: not held)" : ""}`).join(" · ")
      : null,
    verdict: !sizes ? "not measured" : sizes.over.length ? "missed" : "met",
    missed: sizes ? sizes.over : [],
  });

  const memoryHeld = launches.filter((l) => l.system !== "Linux");
  const memoryMissed = memoryHeld.filter((l) => l.memoryBytes.median >= MEMORY_BUDGET_BYTES).map((l) => l.system);
  const linuxOver = launches.some((l) => l.system === "Linux" && l.memoryBytes.median >= MEMORY_BUDGET_BYTES);
  rows.push({
    id: "PERF-3",
    what: "Memory, one window and no sessions",
    budget: "under 150 MB, webview included",
    figure: launches.length ? bySystem((l) => l.memoryBytes.median, megabytes) : null,
    verdict: !launches.length ? "not measured" : memoryMissed.length ? "missed" : linuxOver ? "met where held; over on Linux, reported (SSH-141)" : "met",
    missed: memoryMissed,
  });

  for (const [id, what, budget] of [
    ["PERF-4", "Memory per extra idle session", "under 15 MB"],
    ["PERF-5", "Key press to its byte handed to the session", "median and 95th under 5 ms, 99th under 20 ms"],
    ["PERF-6", "While a session shows 100 MB of output", "no 100 ms without drawing; another session's typing 95th under 20 ms"],
  ]) {
    rows.push({ id, what, budget, figure: `by hand: ${BY_HAND[id]}`, verdict: "not measured by the release yet", missed: [] });
  }

  rows.push({
    id: "PERF-7",
    what: "A tree of 2,000 connections",
    budget: "filtering answers within one frame (16 ms)",
    figure: tree ? `median ${tree.filterMs.median.toFixed(2)} ms, longest ${tree.filterMs.max.toFixed(2)} ms (${tree.system})` : null,
    verdict: !tree ? "not measured" : tree.filterMs.median >= FRAME_MS ? "missed" : "met",
    missed: tree && tree.filterMs.median >= FRAME_MS ? [tree.system] : [],
  });

  rows.push({
    id: "PERF-8",
    what: "Multi-input to 50 sessions",
    budget: "each within 10 ms of the first",
    figure: "nothing to measure: sending to several sessions at once is not built yet",
    verdict: "not built",
    missed: [],
  });
  return rows;
}

function installerKind(name) {
  if (name.endsWith("-setup.exe")) return "NSIS";
  if (name.endsWith(".dmg")) return "dmg";
  if (name.endsWith(".deb")) return "deb";
  if (name.endsWith(".rpm")) return "rpm";
  if (name.endsWith(".AppImage")) return "AppImage";
  return name;
}

/** The section of the release notes. */
export function formatBudgets(rows) {
  const cell = (text) => String(text ?? "—").replaceAll("|", "\\|");
  return [
    "## Performance budgets",
    "",
    "Measured by the release workflow on GitHub's runners, which are neither the mid-range laptop the budgets are for nor steady machines: a figure here tells a regression, not what a person will see. The rows marked by hand were measured on real machines and are not this release's (docs/product-spec.md).",
    "",
    "| Budget | Target | Measured | |",
    "|---|---|---|---|",
    ...rows.map((row) => `| **${row.id}** ${cell(row.what)} | ${cell(row.budget)} | ${cell(row.figure ?? "not measured")} | ${row.verdict === "missed" ? "**missed**" : cell(row.verdict)} |`),
    "",
  ].join("\n");
}

function report(dist, files) {
  const measured = { launches: [], tree: null };
  for (const file of files) {
    const data = JSON.parse(readFileSync(file, "utf8"));
    if (data.launch) measured.launches.push(data.launch);
    if (data.tree) measured.tree = data.tree;
  }
  measured.launches.sort((a, b) => a.system.localeCompare(b.system));
  const installers = readdirSync(dist)
    .filter((name) => !name.endsWith(".sig") && !name.endsWith(".tar.gz") && !name.endsWith(".json"))
    .map((name) => ({ name, bytes: statSync(join(dist, name)).size }));
  const rows = budgetRows({ ...measured, installers });
  process.stdout.write(formatBudgets(rows));
  const missed = rows.filter((row) => row.verdict === "missed");
  if (missed.length) {
    throw new Error(`Budgets missed: ${missed.map((row) => `${row.id} (${row.missed.join(", ")})`).join("; ")}`);
  }
}

async function main([command, ...args]) {
  switch (command) {
    case "launch": {
      const [binary, out] = args;
      if (!binary || !out) throw new Error("Usage: budgets.mjs launch <app binary> <out.json>");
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
