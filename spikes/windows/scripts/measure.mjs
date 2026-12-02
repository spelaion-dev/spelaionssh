#!/usr/bin/env node
// Phase 0, experiment 3 (SSH-3): builds the spike in release mode, starts the SSH server of
// ssh-server/ in Docker, runs each scenario several times in a fresh process and writes
// results/<label>.json and results/<label>.md.
//
//   node scripts/measure.mjs --label windows
//
// Options:
//   --label <name>       Name of the result files. Default: the platform.
//   --launch-runs <n>    Runs of the `launch` scenario. Default: 10.
//   --move-runs <n>      Runs of the `move` scenario. Default: 3.
//   --only launch|move   Run one scenario only.
//   --skip-build         Use the binary already built.
//   --ssh-host <h>, --ssh-port <p>
//                        An SSH server already running (user and password `spike`, with vim
//                        and htop) instead of starting the container. Default port: 2223.
//   --ssh-user <u>, --ssh-key <file>
//                        Log in to that server as another user, with a key file instead of
//                        the password (the macOS workflow uses the runner's own sshd).
//   --view-answers all   Let every view's terminal answer the program's queries, as a naive
//                        implementation would (default `owner`: only the view attached last,
//                        and nothing produced while a rebuilt screen is drawn).
//   --env KEY=VALUE      Extra environment for the app (repeatable).
//   --note <text>        A line for the summary: what else the machine was doing.
//   --summarize-only     Rewrite results/<label>.md from results/<label>.json; run nothing.

import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const tauriDir = path.join(root, 'src-tauri');
const resultsDir = path.join(root, 'results');
const windows = process.platform === 'win32';
const targetDir = process.env.CARGO_TARGET_DIR ?? path.join(tauriDir, 'target');
const binary = path.join(targetDir, 'release', windows ? 'spike-windows.exe' : 'spike-windows');

function parseArgs(argv) {
  const options = { env: [] };
  for (let i = 0; i < argv.length; i++) {
    const key = argv[i].replace(/^--/, '');
    const value = argv[i + 1] !== undefined && !argv[i + 1].startsWith('--') ? argv[++i] : '1';
    if (key === 'env') options.env.push(value);
    else options[key] = value;
  }
  return options;
}

const options = parseArgs(process.argv.slice(2));
const platformName = { win32: 'windows', darwin: 'macos', linux: 'linux' }[process.platform] ?? process.platform;
const label = options.label ?? platformName;
const launchRuns = Number(options['launch-runs'] ?? 10);
const moveRuns = Number(options['move-runs'] ?? 3);
const sshHost = options['ssh-host'] ?? '127.0.0.1';
const sshPort = Number(options['ssh-port'] ?? 2223);
const ownServer = options['ssh-host'] === undefined && options['ssh-port'] === undefined;
const container = 'spelaionssh-spike-windows-sshd';

function run(command, args, cwd) {
  console.log(`> ${command} ${args.join(' ')}`);
  const result = spawnSync(command, args, { cwd, stdio: 'inherit', shell: windows });
  if (result.status !== 0) {
    console.error(`${command} failed`);
    process.exit(1);
  }
}

function build() {
  if (!fs.existsSync(path.join(root, 'node_modules'))) run('npm', ['ci'], root);
  run('npm', ['run', 'build'], root);
  run('cargo', ['build', '--release'], tauriDir);
}

async function waitForSsh() {
  for (let attempt = 0; attempt < 75; attempt++) {
    const banner = await new Promise((resolve) => {
      const socket = net.connect(sshPort, sshHost);
      socket.setTimeout(500, () => { socket.destroy(); resolve(false); });
      socket.once('data', (data) => { socket.destroy(); resolve(String(data).startsWith('SSH-')); });
      socket.once('error', () => resolve(false));
    });
    if (banner) return;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  console.error(`no SSH server answered on ${sshHost}:${sshPort}`);
  process.exit(1);
}

/** Starts the container of ssh-server/, published on this machine only. */
async function startSshServer() {
  run('docker', ['build', '-t', container, path.join(root, 'ssh-server')], root);
  spawnSync('docker', ['rm', '-f', container], { stdio: 'ignore' });
  run('docker', ['run', '-d', '--rm', '--name', container, '-p', `127.0.0.1:${sshPort}:22`, container], root);
  await waitForSsh();
}

/** What else the machine is doing, as far as a script can tell. */
function machineLoad() {
  const docker = spawnSync('docker', ['ps', '-q'], { encoding: 'utf8' });
  return {
    loadAverage: windows ? null : os.loadavg(),
    freeMemoryGb: Math.round((os.freemem() / 2 ** 30) * 10) / 10,
    dockerContainersRunning: docker.status === 0 ? docker.stdout.trim().split('\n').filter(Boolean).length : null,
  };
}

function runScenario(scenario, index, timeout) {
  return new Promise((resolve) => {
    const out = path.join(os.tmpdir(), `spike-windows-${process.pid}-${scenario}-${index}.json`);
    fs.rmSync(out, { force: true });
    const args = { scenario, out, timeout, 'ssh-host': sshHost, 'ssh-port': sshPort };
    if (options['ssh-user']) args['ssh-user'] = options['ssh-user'];
    if (options['view-answers']) args['view-answers'] = options['view-answers'];
    if (options['ssh-key']) args['ssh-key'] = path.resolve(options['ssh-key']);
    const argv = Object.entries(args).flatMap(([k, v]) => [`--${k}`, String(v)]);
    const env = { ...process.env };
    for (const pair of options.env) {
      const at = pair.indexOf('=');
      env[pair.slice(0, at)] = pair.slice(at + 1);
    }
    const load = machineLoad();
    const started = performance.now();
    const ready = {};
    const child = spawn(binary, argv, { cwd: root, env, stdio: ['ignore', 'pipe', 'inherit'] });
    // The app prints `READY <window> <ms since main>` when a window's page is usable.
    readline.createInterface({ input: child.stdout }).on('line', (line) => {
      const match = /^READY (\S+) ([\d.]+)/.exec(line);
      if (match && !ready[match[1]]) ready[match[1]] = { sinceSpawnMs: Math.round((performance.now() - started) * 10) / 10, sinceMainMs: Number(match[2]) };
      else if (!match) console.log(line);
    });
    const killer = setTimeout(() => child.kill('SIGKILL'), (timeout + 30) * 1000);
    child.on('error', (error) => {
      clearTimeout(killer);
      resolve({ scenario, run: index, error: String(error) });
    });
    child.on('exit', (code, signal) => {
      clearTimeout(killer);
      let report;
      try {
        report = JSON.parse(fs.readFileSync(out, 'utf8'));
      } catch {
        report = { error: `no result file (exit ${code ?? signal})` };
      }
      fs.rmSync(out, { force: true });
      delete report.args?.out;
      resolve({ run: index, wallSeconds: (performance.now() - started) / 1000, exit: code ?? signal, ready, load, ...report });
    });
  });
}

// ---------------------------------------------------------------------------------------
// Summary

const fmt = (value, digits = 1) => (typeof value === 'number' && Number.isFinite(value) ? value.toFixed(digits) : 'n/a');
const sorted = (values) => values.filter((v) => typeof v === 'number' && Number.isFinite(v)).sort((a, b) => a - b);
const median = (values) => {
  const s = sorted(values);
  return s.length ? s[Math.floor((s.length - 1) / 2)] : NaN;
};
/** "median (min to max, n)" */
const spread = (values, digits = 1) => {
  const s = sorted(values);
  if (!s.length) return 'n/a';
  return `${fmt(median(s), digits)} (${fmt(s[0], digits)} to ${fmt(s[s.length - 1], digits)}, n=${s.length})`;
};

function summarize(reports, meta) {
  const lines = [];
  const host = reports.find((r) => r.host)?.host ?? {};
  const describe = reports.find((r) => r.firstWindow?.describe)?.firstWindow.describe ?? {};
  lines.push(`# Windows spike results: ${label}`, '');
  lines.push(`- Date: ${meta.date}`);
  lines.push(`- System: ${host.osVersion ?? 'n/a'} (${host.os ?? 'n/a'}/${host.arch ?? 'n/a'}), kernel ${host.kernel ?? 'n/a'}`);
  lines.push(`- CPU: ${meta.cpu}; RAM ${meta.ramGb} GB`);
  lines.push(`- Webview: ${host.webview ?? 'n/a'}; Tauri ${host.tauri ?? 'n/a'}; release build: ${host.debugBuild === false}; terminal renderer: ${describe.renderer ?? 'n/a'}${describe.webglError ? ` (${describe.webglError})` : ''}`);
  lines.push(`- Display: device pixel ratio ${describe.devicePixelRatio ?? 'n/a'}; session ${host.env?.XDG_SESSION_TYPE ?? 'n/a'}; GDK_BACKEND ${host.env?.GDK_BACKEND ?? 'unset'}; WSL ${host.env?.WSL_DISTRO_NAME ?? 'no'}; CI ${host.env?.GITHUB_ACTIONS ?? 'no'}`);
  const loads = reports.map((r) => r.load).filter(Boolean);
  if (loads.length) {
    lines.push(`- Machine meanwhile: ${spread(loads.map((l) => l.freeMemoryGb))} GB free; ${loads[0].dockerContainersRunning ?? 'n/a'} Docker containers running${loads[0].loadAverage ? `; load average ${spread(loads.map((l) => l.loadAverage[0]), 2)}` : ''}`);
  }
  if (meta.note) lines.push(`- Note: ${meta.note}`);
  lines.push('', 'Memory: `rss` adds up the resident memory of the app and every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows (Task Manager) and the proportional set size (PSS) on Linux. `exclusive` is the commit charge (private bytes) on Windows and the unique set size (USS) on Linux. Each figure is the median of five readings taken after the window settled for 3 s (2 s in `move`). Spreads are "median (min to max, n)" over runs.', '');

  const launches = reports.filter((r) => r.scenario === 'launch' && !r.error);
  if (launches.length) {
    lines.push('## Launch to a usable window', '');
    lines.push('Usable: the page has an xterm.js terminal open and has drawn two frames. No session yet (PERF-1, PERF-3).', '');
    lines.push('| Measure | Median (min to max, n) |', '|---|---|');
    lines.push(`| Process spawned -> first window usable (ms) | ${spread(launches.map((r) => r.ready?.w1?.sinceSpawnMs))} |`);
    lines.push(`| \`main\` -> first window usable (ms) | ${spread(launches.map((r) => r.firstWindow.usableSinceMainMs))} |`);
    lines.push(`| First run only, spawned -> usable (ms) | ${fmt(launches[0].ready?.w1?.sinceSpawnMs)} |`);
    const extraOpen = launches.flatMap((r) => r.extraWindows.map((w) => w.window.usableMs));
    lines.push(`| Extra window: asked -> usable (ms) | ${spread(extraOpen)} |`, '');

    lines.push('## Memory per window, no session', '');
    lines.push('| Windows open | rss MB | private MB | exclusive MB | Processes |', '|---|---|---|---|---|');
    const row = (title, mems) => `| ${title} | ${spread(mems.map((m) => m?.rssMb), 0)} | ${spread(mems.map((m) => m?.privateMb), 0)} | ${spread(mems.map((m) => m?.exclusiveMb), 0)} | ${spread(mems.map((m) => m?.processCount), 0)} |`;
    lines.push(row('1', launches.map((r) => r.firstWindow.memory)));
    const count = Math.max(...launches.map((r) => r.extraWindows.length));
    for (let i = 0; i < count; i++) lines.push(row(String(i + 2), launches.map((r) => r.extraWindows[i]?.memory)));
    lines.push(row('1 again, after closing the others', launches.map((r) => r.afterClosingExtra)));
    lines.push('');
    const deltas = (pick) => launches.flatMap((r) => {
      const all = [r.firstWindow.memory, ...r.extraWindows.map((w) => w.memory)];
      return all.slice(1).map((m, i) => pick(m) - pick(all[i]));
    });
    lines.push('| Each extra window adds | rss MB | private MB | exclusive MB |', '|---|---|---|---|');
    lines.push(`| (every step of every run) | ${spread(deltas((m) => m.rssMb))} | ${spread(deltas((m) => m.privateMb))} | ${spread(deltas((m) => m.exclusiveMb))} |`, '');
    const sample = launches[Math.floor(launches.length / 2)];
    const procs = (m) => m.processes.map((p) => `${p.name} ${fmt(p.privateMb, 0)}`).join(', ');
    lines.push(`Processes in one run (private MB): one window: ${procs(sample.firstWindow.memory)}. With ${sample.extraWindows.length + 1} windows: ${procs(sample.extraWindows.at(-1).memory)}.`, '');
  }

  const moves = reports.filter((r) => r.scenario === 'move' && !r.error);
  if (moves.length) {
    lines.push('## The session does not reconnect', '');
    lines.push('| Run | Client TCP connections | Shell pid before / after | Connection seen by the server, before / after | SSH sessions of the user on the server, before / after | Attaches / detaches | First window closed, session shown in | Same shell and connection |');
    lines.push('|---|---|---|---|---|---|---|---|');
    for (const r of moves) {
      const n = r.noReconnect;
      lines.push(`| ${r.run} | ${n.clientConnects} | ${n.before.shellPid} / ${n.after.shellPid} | ${n.before.connection} / ${n.after.connection} | ${n.before.sshSessionsOfUser} / ${n.after.sshSessionsOfUser} | ${n.session.attaches} / ${n.session.detaches} | ${n.lastView} (${n.afterShownInLastView ? 'output shown' : 'NOT shown'}) | ${n.sameShellAndConnection} |`);
    }
    lines.push('');
    const vim = moves.map((r) => r.cases.find((c) => c.case === 'vim')?.extra).filter(Boolean);
    if (vim.length) lines.push(`vim kept its unsaved text through the moves: ${vim.map((v) => `${v.typedBeforeStillThere} of 5 lines typed before, text typed after shown: ${v.typedAfterShown}`).join('; ')}.`, '');

    lines.push('## What the terminals answered', '');
    lines.push(`Nobody types into a view during \`move\`: everything the scenario types goes to the session through the core. Every input a view sent is therefore its terminal answering a query (of the program, or of a replayed one). Policy: ${[...new Set(moves.map((r) => r.connect.viewAnswers))].join(', ')} (\`All\`: every view's answer reaches the program; \`Owner\`: only the view attached last, and nothing produced while a rebuilt screen is drawn).`, '');
    lines.push('| Run | Inputs from views | While drawing a rebuilt screen | From a view that was not the owner | Reached the program | Distinct answers |', '|---|---|---|---|---|---|');
    for (const r of moves) {
      const inputs = r.noReconnect.session.viewInputs ?? [];
      const distinct = [...new Set(inputs.map((i) => i.bytes))].slice(0, 6).map((b) => `\`${b}\``).join(', ');
      lines.push(`| ${r.run} | ${inputs.length} | ${inputs.filter((i) => i.duringRebuild).length} | ${inputs.filter((i) => !i.wasOwner).length} | ${inputs.filter((i) => i.accepted).length} | ${distinct} |`);
    }
    lines.push('');

    lines.push('## The screen after a move', '');
    lines.push('Each move attaches a fresh terminal in another window, rebuilds its screen one way, and detaches the window it came from. The moved view is then compared with a window that watched the session from the start, at the same offset of the stream: text of each of the 40 rows, a signature of each row\'s colors and attributes, the cursor, and which buffer (normal or alternate) is active.', '');
    lines.push('- `replay`: the last 1 MiB of output, as it was (what ADR-004 says).');
    lines.push('- `replay-redraw`: the same, then the PTY is made one row shorter and back, so the program redraws.');
    lines.push('- `snapshot`: the core\'s own copy of the screen (`vt100`), written out as escape codes. No history.');
    lines.push('- `replay-snapshot`: the replay for the history, then the snapshot on top.', '');
    lines.push('| Case | Way | Identical screens | Rows equal (text / attributes), worst run | Cursor equal | Buffer equal | History equal | Ring wrapped | Rebuilt bytes | Attach to drawn ms |');
    lines.push('|---|---|---|---|---|---|---|---|---|---|');
    for (const caseName of ['shell', 'vim', 'htop-fresh', 'htop-wrapped']) {
      for (const strategy of ['replay', 'replay-redraw', 'snapshot', 'replay-snapshot']) {
        const found = moves.map((r) => r.cases.find((c) => c.case === caseName)?.moves.find((m) => m.strategy === strategy)).filter(Boolean);
        if (!found.length) continue;
        const ok = found.filter((m) => !m.comparison.error);
        const worst = ok.reduce((w, m) => (!w || m.comparison.rowsTextEqual + m.comparison.rowsAttributesEqual < w.comparison.rowsTextEqual + w.comparison.rowsAttributesEqual ? m : w), null);
        const count = (pick) => `${ok.filter(pick).length}/${found.length}`;
        lines.push(`| ${caseName} | ${strategy} | ${count((m) => m.comparison.screenIdentical)} | ${worst ? `${worst.comparison.rowsTextEqual} / ${worst.comparison.rowsAttributesEqual} of ${worst.comparison.rows}` : 'n/a'} | ${count((m) => m.comparison.cursorEqual)} | ${count((m) => m.comparison.bufferType.reference === m.comparison.bufferType.moved)} | ${count((m) => m.comparison.scrollbackEqual)} | ${count((m) => m.attached.ringWrapped)} | ${spread(found.map((m) => m.attached.rebuildBytes), 0)} | ${spread(found.map((m) => m.attachedToDrawnMs))} |`);
      }
    }
    lines.push('');
    const quits = moves.map((r) => r.cases.find((c) => c.case === 'htop-wrapped')?.extra?.afterHtopQuit).filter(Boolean);
    if (quits.length) {
      lines.push('After htop exits, in the wrapped case (a view moved with each way, compared with the reference once the shell is back):', '');
      lines.push('| Way | Identical screens | Rows equal (text / attributes), worst run | Buffer equal |', '|---|---|---|---|');
      for (const way of ['replay', 'replay-snapshot']) {
        const found = quits.map((q) => q[way]).filter((c) => c && !c.error);
        const worst = found.reduce((w, c) => (!w || c.rowsTextEqual + c.rowsAttributesEqual < w.rowsTextEqual + w.rowsAttributesEqual ? c : w), null);
        lines.push(`| ${way} | ${found.filter((c) => c.screenIdentical).length}/${quits.length} | ${worst ? `${worst.rowsTextEqual} / ${worst.rowsAttributesEqual} of ${worst.rows}` : 'n/a'} | ${found.filter((c) => c.bufferType.reference === c.bufferType.moved).length}/${quits.length} |`);
      }
      lines.push('');
    }
    const failures = moves.flatMap((r) => r.cases.flatMap((c) => c.moves.filter((m) => m.comparison.error).map((m) => `run ${r.run}, ${c.case}, ${m.strategy}: ${m.comparison.error}`)));
    if (failures.length) lines.push('Comparisons that could not be made:', '', ...failures.map((f) => `- ${f}`), '');
    const example = moves.flatMap((r) => r.cases.flatMap((c) => c.moves.filter((m) => !m.comparison.error && !m.comparison.screenIdentical).map((m) => ({ run: r.run, case: c.case, m })))).slice(0, 6);
    if (example.length) {
      lines.push('### Examples of rows that differ', '');
      for (const { run, case: caseName, m } of example) {
        lines.push(`- run ${run}, ${caseName}, ${m.strategy}: cursor ${JSON.stringify(m.comparison.cursor)}, buffer ${JSON.stringify(m.comparison.bufferType)}`);
        for (const d of m.comparison.differingRows.slice(0, 3)) {
          lines.push(`  - row ${d.row}: reference \`${d.reference.slice(0, 90).replaceAll('`', "'")}\` / moved \`${d.moved.slice(0, 90).replaceAll('`', "'")}\``);
        }
      }
      lines.push('');
    }

    lines.push('## Memory with the session', '');
    lines.push('| Windows | rss MB | private MB | exclusive MB | Processes |', '|---|---|---|---|---|');
    const memRow = (title, pick) => `| ${title} | ${spread(moves.map((r) => pick(r)?.rssMb), 0)} | ${spread(moves.map((r) => pick(r)?.privateMb), 0)} | ${spread(moves.map((r) => pick(r)?.exclusiveMb), 0)} | ${spread(moves.map((r) => pick(r)?.processCount), 0)} |`;
    lines.push(memRow('1, attached to the SSH session', (r) => r.memory.oneWindowWithSession));
    lines.push(memRow('3 (two not attached yet)', (r) => r.memory.threeWindowsWithSession));
    lines.push('', `SSH connection and authentication: ${spread(moves.map((r) => r.connect.connectMs))} ms.`, '');
  }

  const failed = reports.filter((r) => r.error);
  if (failed.length) {
    lines.push('## Failed runs', '');
    for (const r of failed) lines.push(`- ${r.scenario ?? 'run'} ${r.run}: ${r.error}`);
    lines.push('');
  }
  return lines.join('\n');
}

const meta = () => ({
  date: new Date().toISOString(),
  cpu: `${os.cpus()[0]?.model?.trim() ?? 'n/a'}, ${os.cpus().length} threads`,
  ramGb: Math.round(os.totalmem() / 2 ** 30),
  note: options.note ?? null,
});

if (options['summarize-only']) {
  const saved = JSON.parse(fs.readFileSync(path.join(resultsDir, `${label}.json`), 'utf8'));
  fs.writeFileSync(path.join(resultsDir, `${label}.md`), summarize(saved.reports, saved.meta) + '\n');
  console.log(`Written: results/${label}.md`);
  process.exit(0);
}
if (!options['skip-build']) build();
if (!fs.existsSync(binary)) {
  console.error(`no binary at ${binary}`);
  process.exit(1);
}
const wanted = (name) => !options.only || options.only === name;
if (wanted('move')) {
  if (ownServer) await startSshServer();
  else await waitForSsh();
}
const reports = [];
const plan = [
  ...(wanted('launch') ? Array.from({ length: launchRuns }, (_, i) => ['launch', i + 1, 120]) : []),
  ...(wanted('move') ? Array.from({ length: moveRuns }, (_, i) => ['move', i + 1, 900]) : []),
];
for (const [scenario, index, timeout] of plan) {
  console.log(`\n== ${scenario} (${index})`);
  const report = await runScenario(scenario, index, timeout);
  report.scenario ??= scenario;
  console.log(report.error ? `   FAILED: ${report.error}` : `   done in ${report.wallSeconds.toFixed(1)} s`);
  reports.push(report);
  // Let the previous webview's processes go away before the next run is measured.
  await new Promise((resolve) => setTimeout(resolve, 2000));
}
if (wanted('move') && ownServer) spawnSync('docker', ['rm', '-f', container], { stdio: 'ignore' });
fs.mkdirSync(resultsDir, { recursive: true });
const saved = { meta: meta(), reports };
fs.writeFileSync(path.join(resultsDir, `${label}.json`), JSON.stringify(saved, null, 1) + '\n');
const text = summarize(reports, saved.meta);
fs.writeFileSync(path.join(resultsDir, `${label}.md`), text + '\n');
console.log(`\n${text}\n\nWritten: results/${label}.json and results/${label}.md`);
process.exit(reports.some((r) => r.error) ? 1 : 0);
