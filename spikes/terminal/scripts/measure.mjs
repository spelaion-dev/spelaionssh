#!/usr/bin/env node
// Phase 0, experiment 1 (SSH-1): builds the spike in release mode, runs every scenario in a
// fresh process and writes results/<label>.json and results/<label>.md.
//
//   node scripts/measure.mjs --label windows
//   node scripts/measure.mjs --label linux --only flood-webgl-plain,latency
//
// Options:
//   --label <name>     Name of the result files. Default: the platform.
//   --only <a,b>       Run only these scenarios (names as printed).
//   --bytes <n>        Size of a flood. Default: 104857600 (100 MB).
//   --repeat <n>       Times each flood runs. Default: 3.
//   --skip-build       Use the binary already built.
//   --ssh              Also flood from a real SSH shell (needs Docker; see README.md).
//   --env KEY=VALUE    Extra environment for the app (repeatable).
//   --no-os-keys       Do not inject real key presses (they need the window in front).
//   --summarize-only   Rewrite results/<label>.md from results/<label>.json; run nothing.

import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const tauriDir = path.join(root, 'src-tauri');
const resultsDir = path.join(root, 'results');
const windows = process.platform === 'win32';
const binary = path.join(tauriDir, 'target', 'release', windows ? 'spike-terminal.exe' : 'spike-terminal');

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
const bytes = Number(options.bytes ?? 100 * 1024 * 1024);
const repeat = Number(options.repeat ?? 3);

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
  run('cargo', ['build', '--release', ...(options.ssh ? ['--features', 'ssh'] : [])], tauriDir);
}

const osKeys = options['no-os-keys'] ? '0' : '1';
const latency = (name, extra, env = {}) => ({ name, times: 1, timeout: 240, args: { scenario: 'latency', 'os-keys': osKeys, ...extra }, env });
const flood = (name, extra, times = repeat) => ({ name, times, timeout: 900, args: { scenario: 'flood', bytes, ...extra } });
const suite = [
  flood('flood-webgl-plain', { renderer: 'webgl', pattern: 'plain' }),
  flood('flood-webgl-color', { renderer: 'webgl', pattern: 'color' }),
  flood('flood-dom-plain', { renderer: 'dom', pattern: 'plain' }),
  flood('flood-dom-color', { renderer: 'dom', pattern: 'color' }),
  flood('flood-channel-only', { sink: 'null', pattern: 'plain' }),
  // Each batch given to xterm.js whole, instead of in 32 KiB slices, one per task.
  flood('flood-webgl-plain-whole-batches', { renderer: 'webgl', pattern: 'plain', 'slice-bytes': 0 }, 1),
  // The ADR's wording taken literally: never more than one batch per frame.
  flood('flood-webgl-plain-one-batch-per-frame', { renderer: 'webgl', pattern: 'plain', 'flush-when-full': 0, 'batch-max': 1024 * 1024, 'high-water': 2 * 1024 * 1024, 'low-water': 512 * 1024 }, 1),
  latency('latency-idle', {}),
  latency('latency-during-flood', { 'background-flood': 1 }),
  latency('latency-during-flood-whole-batches', { 'background-flood': 1, 'slice-bytes': 0 }),
  // The flood crosses the channel and is dropped: what the channel alone costs the others.
  latency('latency-during-channel-only-flood', { 'background-flood': 1, sink: 'null' }),
  // SSH-112: while another session is typed into, the flooding one sends at most one batch of
  // 128 KiB per frame (src-tauri/src/session.rs, SPIKE_TYPING_CEILING).
  latency('latency-during-flood-typing-ceiling', { 'background-flood': 1 }, { SPIKE_TYPING_CEILING: '131072' }),
  latency('latency-during-channel-only-flood-typing-ceiling', { 'background-flood': 1, sink: 'null' }, { SPIKE_TYPING_CEILING: '131072' }),
  // Smaller ceilings, for a page that draws in software (no GPU): less to draw per frame.
  latency('latency-during-flood-typing-ceiling-64k', { 'background-flood': 1 }, { SPIKE_TYPING_CEILING: '65536' }),
  latency('latency-during-flood-typing-ceiling-32k', { 'background-flood': 1 }, { SPIKE_TYPING_CEILING: '32768' }),
  ...[1000, 2000, 5000, 10000].map((scrollback) => ({ name: `sessions-scrollback-${scrollback}`, times: 1, timeout: 600, args: { scenario: 'sessions', sessions: 20, scrollback } })),
  { name: 'webgl-max', times: 1, timeout: 120, args: { scenario: 'webgl-max', terminals: 20 } },
];
const sshPort = Number(options['ssh-port'] ?? 2222);
const sshContainer = 'spelaionssh-spike-sshd';
if (options.ssh) {
  suite.push(
    flood('flood-ssh', { renderer: 'webgl', source: 'ssh', 'ssh-port': sshPort, 'ssh-command': 'cat /flood.txt; echo; echo END-OF-FLOOD' }),
    latency('latency-ssh', { source: 'ssh', 'ssh-port': sshPort }),
  );
}

/** Starts the container of ssh-server/, published on this machine only. */
async function startSshServer() {
  run('docker', ['build', '-t', sshContainer, path.join(root, 'ssh-server')], root);
  spawnSync('docker', ['rm', '-f', sshContainer], { stdio: 'ignore' });
  run('docker', ['run', '-d', '--rm', '--name', sshContainer, '-p', `127.0.0.1:${sshPort}:22`, sshContainer], root);
  for (let attempt = 0; attempt < 50; attempt++) {
    const banner = await new Promise((resolve) => {
      const socket = net.connect(sshPort, '127.0.0.1');
      socket.setTimeout(500, () => { socket.destroy(); resolve(false); });
      socket.once('data', (data) => { socket.destroy(); resolve(String(data).startsWith('SSH-')); });
      socket.once('error', () => resolve(false));
    });
    if (banner) return;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  console.error('the SSH server did not come up');
  process.exit(1);
}

function runScenario(entry, index) {
  return new Promise((resolve) => {
    const out = path.join(os.tmpdir(), `spike-terminal-${process.pid}-${entry.name}-${index}.json`);
    fs.rmSync(out, { force: true });
    const args = Object.entries({ ...entry.args, out, timeout: entry.timeout }).flatMap(([k, v]) => [`--${k}`, String(v)]);
    const env = { ...process.env, ...(entry.env ?? {}) };
    for (const pair of options.env) {
      const at = pair.indexOf('=');
      env[pair.slice(0, at)] = pair.slice(at + 1);
    }
    // Injected keys travel through X11: under Wayland they would not reach the window. A
    // Wayland session often exports GDK_BACKEND itself (Hyprland: "wayland,x11,*"), so only
    // a value given with --env is kept.
    const backendGiven = options.env.some((pair) => pair.startsWith('GDK_BACKEND='));
    if (process.platform === 'linux' && entry.args.scenario === 'latency' && entry.args['os-keys'] === '1' && env.DISPLAY && !backendGiven) {
      env.GDK_BACKEND = 'x11';
    }
    const started = Date.now();
    const child = spawn(binary, args, { cwd: root, env, stdio: ['ignore', 'inherit', 'inherit'] });
    const killer = setTimeout(() => child.kill('SIGKILL'), (entry.timeout + 30) * 1000);
    child.on('error', (error) => {
      clearTimeout(killer);
      resolve({ name: entry.name, run: index, error: String(error) });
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
      resolve({ name: entry.name, run: index, wallSeconds: (Date.now() - started) / 1000, exit: code ?? signal, ...report });
    });
  });
}

const median = (values) => {
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.floor((sorted.length - 1) / 2)];
};
const fmt = (value, digits = 1) => (typeof value === 'number' && Number.isFinite(value) ? value.toFixed(digits) : 'n/a');

function summarize(reports) {
  const lines = [];
  const host = reports.find((r) => r.host)?.host ?? {};
  const env = reports.find((r) => r.result?.env)?.result.env ?? {};
  lines.push(`# Terminal spike results: ${label}`, '');
  lines.push(`- Date: ${(options['summarize-only'] ? fs.statSync(path.join(resultsDir, `${label}.json`)).mtime : new Date()).toISOString()}`);
  lines.push(`- System: ${host.osVersion ?? os.version()} (${host.os ?? process.platform}/${host.arch ?? process.arch}), kernel ${host.kernel ?? 'n/a'}`);
  lines.push(`- CPU: ${os.cpus()[0]?.model?.trim() ?? 'n/a'}, ${os.cpus().length} threads; RAM ${fmt(os.totalmem() / 2 ** 30, 0)} GB`);
  lines.push(`- Webview: ${host.webview ?? 'n/a'}; Tauri ${host.tauri ?? 'n/a'}; release build: ${host.debugBuild === false}`);
  lines.push(`- WebGL2: ${env.webgl?.webgl2 ?? 'n/a'}; renderer: ${env.webgl?.renderer ?? 'n/a'}`);
  lines.push(`- Display: device pixel ratio ${env.devicePixelRatio ?? 'n/a'}; session ${host.env?.XDG_SESSION_TYPE ?? 'n/a'}; GDK_BACKEND ${host.env?.GDK_BACKEND ?? 'unset'}; WSL ${host.env?.WSL_DISTRO_NAME ?? 'no'}; CI ${host.env?.GITHUB_ACTIONS ?? 'no'}`);
  lines.push(`- Input reached Rust as raw bytes: ${host.jsonInputs === 0 ? 'yes' : `NO (${host.jsonInputs} JSON bodies)`}`);
  lines.push('', '`rss` adds up the resident memory of the app and of every webview process (shared pages counted once per process: an upper bound). `private` is the private working set on Windows and the proportional set size on Linux; it is not available on macOS.', '');

  const floods = reports.filter((r) => r.result?.scenario === 'flood' && !r.result.error);
  if (floods.length > 0) {
    lines.push('## Flood', '');
    lines.push('| Scenario | Runs | MB | Seconds (min / median / max) | MB/s | Complete | Renderer | Peak rss MB | Peak private MB | Before rss / private MB | Frame gap p50 / p99 / max ms | Gaps > 100 ms | Timer late max ms | Native loop max ms | Max unacknowledged KiB | Other session echo p50 / p99 / max ms (idle) | (during flood) |');
    lines.push('|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|');
    for (const name of [...new Set(floods.map((r) => r.name))]) {
      const runs = floods.filter((r) => r.name === name).map((r) => r.result);
      const seconds = runs.map((r) => r.seconds);
      const worst = (pick) => Math.max(...runs.map(pick));
      const mid = runs.find((r) => r.seconds === median(seconds));
      const echo = (e) => `${fmt(e?.p50)} / ${fmt(e?.p99)} / ${fmt(e?.max)}`;
      lines.push(
        `| ${name} | ${runs.length} | ${fmt(mid.megabytes, 0)} | ${fmt(Math.min(...seconds), 2)} / ${fmt(median(seconds), 2)} / ${fmt(Math.max(...seconds), 2)} | ${fmt(mid.megabytes / median(seconds))} | ${runs.every((r) => r.complete)} | ${mid.sink === 'null' ? 'none' : mid.views.main.renderer}${mid.views.main.contextLosses ? ' (context lost)' : ''} | ${fmt(worst((r) => r.memory.peakRssMb), 0)} | ${fmt(worst((r) => r.memory.peakPrivateMb), 0)} | ${fmt(mid.memory.beforeMb.rssMb, 0)} / ${fmt(mid.memory.beforeMb.privateMb, 0)} | ${fmt(mid.frames.gapMs.p50)} / ${fmt(worst((r) => r.frames.gapMs.p99))} / ${fmt(worst((r) => r.frames.gapMs.max))} | ${worst((r) => r.frames.gapsOver100ms)} | ${fmt(worst((r) => r.timers.lateMs.max))} | ${fmt(worst((r) => r.nativeLoopMs.max))} | ${fmt(worst((r) => r.flowStats.maxOutstanding) / 1024, 0)} | ${echo(mid.otherSession.idle.echoMs)} | ${echo(mid.otherSession.duringFlood.echoMs)} |`,
      );
    }
    lines.push('');
  }

  const latencies = reports.filter((r) => r.result?.scenario === 'latency' && !r.result.error);
  for (const { name, result: latency } of latencies) {
    const row = (title, s) => `| ${title} | ${s?.n ?? 0} | ${fmt(s?.p50, 2)} | ${fmt(s?.p95, 2)} | ${fmt(s?.p99, 2)} | ${fmt(s?.max, 2)} |`;
    const load = latency.backgroundFlood ? `another session in the window ${latency.backgroundFlood.sink === 'null' ? 'receiving and dropping' : 'showing'} ${fmt(latency.backgroundFlood.megabytesPerSecond)} MB/s` : 'nothing else running';
    lines.push(`## Typing latency: ${name} (${load})`, '');
    lines.push('| Path | Samples | p50 ms | p95 ms | p99 ms | max ms |', '|---|---|---|---|---|---|');
    lines.push(row('Real key press -> byte in the Rust command (one way, includes the system delivering the key)', latency.osKeys?.pressToInputMs));
    // Only Chromium stamps key events on the page's clock; WebKitGTK's stamps came out
    // hundreds of milliseconds away from it, so the difference means nothing there.
    if (/Chrome\//.test(latency.env?.userAgent ?? '')) lines.push(row('Key event in the page -> xterm.js hands the bytes over', latency.osKeys?.keyEventToOnDataMs));
    else lines.push('| Key event in the page -> xterm.js hands the bytes over | not valid in this webview: its key events are not stamped on the page\'s clock | | | | |');
    lines.push(row('Page -> Rust command -> back (IPC round trip)', latency.fromPage.invokeMs));
    lines.push(row('Page -> Rust -> echo processed by the terminal', latency.fromPage.echoMs));
    lines.push('');
    if (latency.osKeys?.stopped || latency.osKeys?.failed || latency.osKeys?.skipped || latency.osKeys?.lost) {
      lines.push(`Real key presses: ${latency.osKeys.stopped ?? latency.osKeys.failed ?? latency.osKeys.skipped ?? 'some were lost'} (lost: ${latency.osKeys.lost ?? 'n/a'}).`, '');
    }
  }

  const sessions = reports.filter((r) => r.result?.scenario === 'sessions' && !r.result.error).map((r) => r.result);
  if (sessions.length > 0) {
    lines.push('## Memory with many sessions', '');
    lines.push('| Sessions | Scrollback | Size | Buffers full | Window, no terminal (rss / private MB) | One session | All sessions | All, later | First session costs | Each extra session costs (rss / private MB) |');
    lines.push('|---|---|---|---|---|---|---|---|---|---|');
    for (const s of sessions) {
      const m = (x) => `${fmt(x.rssMb, 0)} / ${fmt(x.privateMb, 0)}`;
      lines.push(`| ${s.sessions} | ${s.scrollback} | ${s.cols}x${s.rows} | ${s.allBuffersFull} | ${m(s.memory.emptyWindow)} | ${m(s.memory.oneSession)} | ${m(s.memory.allSessions)} | ${m(s.memory.allSessionsLater)} | ${fmt(s.firstSessionMb.rssMb)} / ${fmt(s.firstSessionMb.privateMb)} | ${fmt(s.perExtraSessionLaterMb.rssMb)} / ${fmt(s.perExtraSessionLaterMb.privateMb)} |`);
    }
    lines.push('');
  }

  const webgl = reports.find((r) => r.result?.scenario === 'webgl-max' && !r.result.error)?.result;
  if (webgl) {
    lines.push('## WebGL', '');
    lines.push(`Of ${webgl.terminals} terminals drawing at once, ${webgl.startedWithWebgl} started with WebGL and ${webgl.stillWebgl} still had it after a few seconds (${webgl.contextLosses} contexts lost).${webgl.errors.length ? ` Errors: ${webgl.errors.join('; ')}` : ''}`, '');
  }

  const failed = reports.filter((r) => r.error || r.result?.error);
  if (failed.length > 0) {
    lines.push('## Failed runs', '');
    for (const r of failed) lines.push(`- ${r.name} (run ${r.run}): ${r.error ?? r.result.error}`);
    lines.push('');
  }
  return lines.join('\n');
}

if (options['summarize-only']) {
  const saved = JSON.parse(fs.readFileSync(path.join(resultsDir, `${label}.json`), 'utf8'));
  fs.writeFileSync(path.join(resultsDir, `${label}.md`), summarize(saved) + '\n');
  console.log(`Written: results/${label}.md`);
  process.exit(0);
}
if (!options['skip-build']) build();
if (!fs.existsSync(binary)) {
  console.error(`no binary at ${binary}`);
  process.exit(1);
}
const only = options.only ? new Set(options.only.split(',')) : null;
const needsSsh = options.ssh && suite.some((entry) => entry.args.source === 'ssh' && (!only || only.has(entry.name)));
if (needsSsh) await startSshServer();
const reports = [];
for (const entry of suite) {
  if (only && !only.has(entry.name)) continue;
  for (let index = 1; index <= entry.times; index++) {
    console.log(`\n== ${entry.name} (${index}/${entry.times})`);
    const report = await runScenario(entry, index);
    const problem = report.error ?? report.result?.error;
    console.log(problem ? `   FAILED: ${problem}` : `   done in ${report.wallSeconds.toFixed(1)} s`);
    reports.push(report);
    // Let the previous webview's processes go away before the next run is measured.
    await new Promise((resolve) => setTimeout(resolve, 2000));
  }
}
if (needsSsh) spawnSync('docker', ['rm', '-f', sshContainer], { stdio: 'ignore' });
fs.mkdirSync(resultsDir, { recursive: true });
fs.writeFileSync(path.join(resultsDir, `${label}.json`), JSON.stringify(reports, null, 1) + '\n');
const text = summarize(reports);
fs.writeFileSync(path.join(resultsDir, `${label}.md`), text + '\n');
console.log(`\n${text}\n\nWritten: results/${label}.json and results/${label}.md`);
process.exit(reports.some((r) => r.error || r.result?.error) ? 1 : 0);
