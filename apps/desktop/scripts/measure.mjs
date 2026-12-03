#!/usr/bin/env node
// PERF-5 and PERF-6 in the app (SSH-152): builds the measurement build (`--features measure`,
// never shipped), starts it over a personal folder of its own with two servers on
// testing/docker's target, drives it over the DevTools protocol (WebView2 on Windows) and
// writes measurements/<label>.json and measurements/<label>.md.
//
//   node scripts/measure.mjs --label windows
//
// Needs testing/docker up and its variables (SPELAION_TEST_SSH_TARGET, SPELAION_TEST_KEYS),
// Docker to write the flood file in the target's container, and the PC left alone: the key
// presses are real and go to the window in front (the app stops pressing when its page loses
// the focus). About five minutes.
//
// Options:
//   --label <name>       Name of the result files. Default: the platform.
//   --container <name>   The target's container. Default: spelaionssh-testing-target-1.
//   --bytes <n>          Size of the flood. Default: 104857600 (100 MB).
//   --repeat <n>         Times the visible flood runs. Default: 3.
//   --keys <n>           Key presses per latency run. Default: 200.
//   --port <n>           DevTools port. Default: 9339.
//   --skip-build         Use the binary already built.
//
// What it measures, as phase 0 did (spikes/terminal/scripts/measure.mjs), so the figures compare:
// - latency-idle (PERF-5): real key presses into a connected shell, timed from the press to
//   the key's bytes arriving in `terminal_input`, with nothing else running in the window.
// - flood (PERF-6): `cat` of the flood file in a session on screen, timed from Enter to the
//   session's end (`exit` after it), with the gaps between the page's animation frames.
// - latency-during-flood (PERF-6): the same key presses into a session while another session
//   of the window floods without end. Tabs only show one session at a time (split panes are
//   SSH-40), so the flooding one is in a tab behind, where its terminal parses but does not
//   draw; the frame gaps are recorded too.

import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const root = path.resolve(desktop, '..', '..');
const windows = process.platform === 'win32';
const targetDir = process.env.CARGO_TARGET_DIR ?? path.join(root, 'target');
const binary = path.join(targetDir, 'release', windows ? 'spelaionssh-desktop.exe' : 'spelaionssh-desktop');

function parseArgs(argv) {
  const options = {};
  for (let i = 0; i < argv.length; i++) {
    const key = argv[i].replace(/^--/, '');
    options[key] = argv[i + 1] !== undefined && !argv[i + 1].startsWith('--') ? argv[++i] : '1';
  }
  return options;
}
const options = parseArgs(process.argv.slice(2));
const label = options.label ?? ({ win32: 'windows', darwin: 'macos', linux: 'linux' }[process.platform] ?? process.platform);
const container = options.container ?? 'spelaionssh-testing-target-1';
const bytes = Number(options.bytes ?? 100 * 1024 * 1024);
const repeat = Number(options.repeat ?? 3);
const keyCount = Number(options.keys ?? 200);
const port = Number(options.port ?? 9339);
const FLOOD_FILE = '/tmp/spelaion-flood.txt';

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function run(command, args, cwd) {
  console.log(`> ${command} ${args.join(' ')}`);
  const result = spawnSync(command, args, { cwd, stdio: 'inherit', shell: windows });
  if (result.status !== 0) throw new Error(`${command} failed`);
}

function output(command, args) {
  const result = spawnSync(command, args, { encoding: 'utf8', shell: false });
  return result.status === 0 ? result.stdout.trim() : null;
}

// ---------------------------------------------------------------- the personal folder

function personalFolder() {
  const target = process.env.SPELAION_TEST_SSH_TARGET;
  const keysEnv = process.env.SPELAION_TEST_KEYS;
  if (!target || !keysEnv) throw new Error('SPELAION_TEST_SSH_TARGET and SPELAION_TEST_KEYS are needed: load testing/docker/test.env');
  const keys = path.resolve(root, keysEnv);
  const [host, portText] = [target.slice(0, target.lastIndexOf(':')), target.slice(target.lastIndexOf(':') + 1)];
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'spelaionssh-measure-'));
  const identity = path.join(keys, 'id_ed25519').replaceAll('\\', '/');
  fs.mkdirSync(path.join(dir, 'servers'), { recursive: true });
  for (const name of ['Typing', 'Flood']) {
    fs.writeFileSync(
      path.join(dir, 'servers', `${name.toLowerCase()}.toml`),
      `schema_version = 1\nname = "${name}"\nhost = "${host}"\nport = ${portText}\nuser = "spelaion"\nauth = ["key"]\nidentity_file = '${identity}'\n`,
    );
  }
  const hostKey = fs.readFileSync(path.join(keys, 'hostkeys', 'target', 'ssh_host_ed25519_key.pub'), 'utf8').split(/\s+/).slice(0, 2).join(' ');
  const name = portText === '22' ? host : `[${host}]:${portText}`;
  fs.writeFileSync(path.join(dir, 'known_hosts'), `${name} ${hostKey}\n`);
  return dir;
}

/** The flood file in the target's container: lines of 79 printable characters. */
function floodFile() {
  const line = 'The quick brown fox jumps over the lazy dog 0123456789 ABCDEFGHIJKLMNOPQRSTUVWXY';
  // Without a shell on this side: cmd.exe would split the script of `sh -c` into words.
  const script = `test "$(stat -c %s ${FLOOD_FILE} 2>/dev/null)" = "${bytes}" || yes '${line.slice(0, 79)}' | head -c ${bytes} > ${FLOOD_FILE}; stat -c %s ${FLOOD_FILE}`;
  const made = spawnSync('docker', ['exec', container, 'sh', '-c', script], { encoding: 'utf8' });
  if (made.status !== 0 || made.stdout.trim() !== String(bytes)) throw new Error(`the flood file was not written in ${container}: ${made.stderr || made.stdout}`);
}

// ---------------------------------------------------------------- the machine

function machine() {
  const powershell = (command) => (windows ? output('powershell', ['-NoProfile', '-Command', command]) : null);
  const busy = windows
    ? // Not Get-Counter: its counter names are translated with the system's language.
      powershell('(Get-CimInstance Win32_Processor | Measure-Object -Property LoadPercentage -Average).Average')
    : null;
  const builders = windows
    ? powershell("(Get-Process -Name cargo,rustc,node,link,cl -ErrorAction SilentlyContinue | Measure-Object).Count")
    : null;
  return {
    os: `${os.version()} (${os.release()}, ${process.platform}/${process.arch})`,
    cpu: `${os.cpus()[0]?.model?.trim()}, ${os.cpus().length} threads`,
    ramGb: Math.round(os.totalmem() / 2 ** 30),
    gpu: powershell('(Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }) -join ", "'),
    cpuBusyPercentBefore: busy === null || busy === '' ? null : Number(busy),
    buildProcessesBefore: builders === null ? null : Number(builders),
    dockerContainers: output('docker', ['ps', '-q'])?.split(/\s+/).filter(Boolean).length ?? null,
  };
}

// ---------------------------------------------------------------- the app over DevTools

async function connect() {
  for (let attempt = 0; attempt < 120; attempt++) {
    try {
      const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      const page = targets.find((t) => t.type === 'page' && !t.url.startsWith('devtools'));
      if (page) {
        const ws = new WebSocket(page.webSocketDebuggerUrl);
        await new Promise((resolve, reject) => {
          ws.addEventListener('open', resolve, { once: true });
          ws.addEventListener('error', reject, { once: true });
        });
        let id = 0;
        const pending = new Map();
        ws.addEventListener('message', (event) => {
          const message = JSON.parse(event.data);
          if (message.id && pending.has(message.id)) {
            pending.get(message.id)(message);
            pending.delete(message.id);
          }
        });
        const evaluate = (expression) =>
          new Promise((resolve, reject) => {
            const n = ++id;
            pending.set(n, (message) => {
              const result = message.result;
              if (result?.exceptionDetails) reject(new Error(JSON.stringify(result.exceptionDetails)));
              else resolve(result?.result?.value);
            });
            ws.send(JSON.stringify({ id: n, method: 'Runtime.evaluate', params: { expression, awaitPromise: true, returnByValue: true } }));
          });
        return { evaluate, close: () => ws.close() };
      }
    } catch {
      // Not up yet.
    }
    await sleep(500);
  }
  throw new Error('the app did not open its DevTools port');
}

const INVOKE = 'window.__TAURI_INTERNALS__.invoke';

async function waitFor(page, what, expression, timeoutMs = 30000) {
  const until = Date.now() + timeoutMs;
  while (Date.now() < until) {
    const value = await page.evaluate(expression);
    if (value) return value;
    await sleep(200);
  }
  throw new Error(`timed out waiting for ${what}`);
}

/** Opens server `name` from the tree in a new tab and waits until it is connected. */
async function open(page, name) {
  const before = await page.evaluate(`${INVOKE}('list_sessions').then((s) => s.map((x) => x.session))`);
  await page.evaluate(`(() => {
    const row = [...document.querySelectorAll('.tree-row')].find((e) => e.innerText.trim().startsWith(${JSON.stringify(name)}));
    row.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
  })()`);
  return waitFor(
    page,
    `${name} connected`,
    `${INVOKE}('list_sessions').then((s) => s.find((x) => !${JSON.stringify(before)}.includes(x.session) && x.state.state === 'connected')?.session ?? null)`,
  );
}

/** Types a line into the terminal on screen, as a paste of one line and Enter. */
async function typeLine(page, line) {
  await page.evaluate(`(() => {
    const area = document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea');
    area.focus();
    const data = new DataTransfer();
    data.setData('text/plain', ${JSON.stringify(line)});
    area.dispatchEvent(new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    area.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 13, bubbles: true, cancelable: true }));
  })()`);
}

async function activate(page, name) {
  await page.evaluate(`(() => {
    const tab = [...document.querySelectorAll('[role="tab"]')].filter((e) => e.innerText.trim().startsWith(${JSON.stringify(name)})).pop();
    tab.click();
  })()`);
  await sleep(500);
}

const startFrames = (page) =>
  page.evaluate(`(() => {
    window.__frames = [];
    window.__framing = true;
    let last = performance.now();
    const tick = (now) => { window.__frames.push(now - last); last = now; if (window.__framing) requestAnimationFrame(tick); };
    requestAnimationFrame(tick);
  })()`);
const stopFrames = (page) => page.evaluate('(() => { window.__framing = false; return window.__frames; })()');

async function keys(page) {
  // A few presses first, not counted: the first keys after the window takes the front were
  // lost in a trial run.
  await page.evaluate(`${INVOKE}('measure_keys', { count: 3, minGapMs: 200, maxGapMs: 300 })`);
  await sleep(500);
  return page.evaluate(`${INVOKE}('measure_keys', { count: ${keyCount}, minGapMs: 60, maxGapMs: 140 })`);
}

function summary(values) {
  if (!values || values.length === 0) return { n: 0 };
  const sorted = [...values].sort((a, b) => a - b);
  const at = (q) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  return { n: sorted.length, p50: at(0.5), p95: at(0.95), p99: at(0.99), max: sorted[sorted.length - 1] };
}
const frameStats = (gaps) => ({ ...summary(gaps), over100ms: gaps.filter((gap) => gap > 100).length });

// ---------------------------------------------------------------- the run

async function measure() {
  if (!options['skip-build']) {
    run('npm', ['run', 'build'], desktop);
    run('cargo', ['build', '--release', '-p', 'spelaionssh-desktop', '--features', 'measure,tauri/custom-protocol'], root);
  }
  if (!fs.existsSync(binary)) throw new Error(`no binary at ${binary}`);
  floodFile();
  const folder = personalFolder();
  const host = machine();
  const app = spawn(binary, [], {
    env: { ...process.env, SPELAION_USER_DIR: folder, WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port}` },
    stdio: ['ignore', 'inherit', 'inherit'],
  });
  const report = { label, date: new Date().toISOString(), host, bytes, results: {} };
  try {
    const page = await connect();
    await waitFor(page, 'the tree', `document.querySelectorAll('.tree-row').length >= 2`);
    // The page says when it gains and loses the focus: no key is pressed while it does not have it.
    await page.evaluate(`(() => {
      const say = (focused) => ${INVOKE}('measure_focus', { focused });
      window.addEventListener('focus', () => say(true));
      window.addEventListener('blur', () => say(false));
      return say(document.hasFocus());
    })()`);
    report.webview = await page.evaluate('navigator.userAgent');
    report.devicePixelRatio = await page.evaluate('window.devicePixelRatio');
    report.renderer = 'the settings default (WebGL while on screen)';

    console.log('== latency-idle');
    await open(page, 'Typing');
    await sleep(1500);
    const idle = await keys(page);
    report.results.latencyIdle = { pressToInputMs: summary(idle.latenciesMs), lost: idle.lost, stopped: idle.stopped };

    report.results.flood = [];
    for (let index = 1; index <= repeat; index++) {
      console.log(`== flood ${index}/${repeat}`);
      const session = await open(page, 'Flood');
      // In front, so the page draws at the display's rate: a page behind is throttled.
      await page.evaluate(`${INVOKE}('measure_keys', { count: 0, minGapMs: 0, maxGapMs: 0 })`);
      await sleep(1000);
      await startFrames(page);
      const started = Date.now();
      await typeLine(page, `cat ${FLOOD_FILE}; exit`);
      // `exit` ends it cleanly: `disconnected`, its reason the exit status.
      await waitFor(page, 'the flood to end', `${INVOKE}('list_sessions').then((s) => s.find((x) => x.session === ${session})?.state.state !== 'connected')`, 600000);
      const seconds = (Date.now() - started) / 1000;
      const gaps = await stopFrames(page);
      report.results.flood.push({ seconds, megabytesPerSecond: bytes / 2 ** 20 / seconds, frameGapMs: frameStats(gaps) });
      await page.evaluate(`${INVOKE}('close_session', { session: ${session} })`);
      await sleep(2000);
    }

    console.log('== latency-during-flood');
    const flooding = await open(page, 'Flood');
    await typeLine(page, `while :; do cat ${FLOOD_FILE}; done`);
    await sleep(1500);
    await activate(page, 'Typing');
    await startFrames(page);
    const during = await keys(page);
    const gaps = await stopFrames(page);
    const still = await page.evaluate(`${INVOKE}('list_sessions').then((s) => s.find((x) => x.session === ${flooding})?.state.state)`);
    report.results.latencyDuringFlood = {
      pressToInputMs: summary(during.latenciesMs),
      lost: during.lost,
      stopped: during.stopped,
      floodStillRunning: still === 'connected',
      frameGapMs: frameStats(gaps),
    };
    await page.evaluate(`${INVOKE}('close_session', { session: ${flooding} })`);
    page.close();
  } finally {
    app.kill();
    await sleep(1000);
    fs.rmSync(folder, { recursive: true, force: true });
  }
  return report;
}

const fmt = (value, digits = 1) => (typeof value === 'number' && Number.isFinite(value) ? value.toFixed(digits) : 'n/a');

function markdown(report) {
  const r = report.results;
  const row = (title, s) => `| ${title} | ${s?.n ?? 0} | ${fmt(s?.p50, 2)} | ${fmt(s?.p95, 2)} | ${fmt(s?.p99, 2)} | ${fmt(s?.max, 2)} |`;
  const lines = [
    `# PERF-5 and PERF-6 in the app: ${report.label}`,
    '',
    `- Date: ${report.date}`,
    `- System: ${report.host.os}`,
    `- CPU: ${report.host.cpu}; RAM ${report.host.ramGb} GB; GPU: ${report.host.gpu ?? 'n/a'}`,
    `- Webview: ${report.webview}; device pixel ratio ${report.devicePixelRatio}`,
    `- Renderer: ${report.renderer}`,
    `- Before the run: CPU ${fmt(report.host.cpuBusyPercentBefore)} % busy; ${report.host.buildProcessesBefore ?? 'n/a'} build processes (cargo, rustc, node, link, cl); ${report.host.dockerContainers ?? 'n/a'} containers running`,
    `- Flood: ${fmt(report.bytes / 2 ** 20, 0)} MB of plain lines, \`cat\` on testing/docker's target over SSH`,
    '',
    '## Typing latency (real key press -> its bytes in `terminal_input`)',
    '',
    '| Run | Samples | p50 ms | p95 ms | p99 ms | max ms |',
    '|---|---|---|---|---|---|',
    row('Idle: nothing else in the window (PERF-5)', r.latencyIdle?.pressToInputMs),
    row('Another session of the window flooding, in a tab behind (PERF-6)', r.latencyDuringFlood?.pressToInputMs),
    '',
    `Lost keys: idle ${r.latencyIdle?.lost ?? 'n/a'}, during the flood ${r.latencyDuringFlood?.lost ?? 'n/a'}.${r.latencyIdle?.stopped ? ` Idle run stopped: ${r.latencyIdle.stopped}.` : ''}${r.latencyDuringFlood?.stopped ? ` Flood run stopped: ${r.latencyDuringFlood.stopped}.` : ''} The flood was still running at the end of the keys: ${r.latencyDuringFlood?.floodStillRunning}.`,
    '',
    '## Flood on screen (PERF-6)',
    '',
    '| Run | Seconds | MB/s | Frame gap p50 / p99 / max ms | Gaps > 100 ms |',
    '|---|---|---|---|---|',
    ...(r.flood ?? []).map((f, i) => `| ${i + 1} | ${fmt(f.seconds, 2)} | ${fmt(f.megabytesPerSecond)} | ${fmt(f.frameGapMs.p50)} / ${fmt(f.frameGapMs.p99)} / ${fmt(f.frameGapMs.max)} | ${f.frameGapMs.over100ms} |`),
    '',
    `Frame gaps while typing during the flood (the typing session on screen): p50 / p99 / max ${fmt(r.latencyDuringFlood?.frameGapMs?.p50)} / ${fmt(r.latencyDuringFlood?.frameGapMs?.p99)} / ${fmt(r.latencyDuringFlood?.frameGapMs?.max)} ms, ${r.latencyDuringFlood?.frameGapMs?.over100ms ?? 'n/a'} over 100 ms.`,
    '',
  ];
  return lines.join('\n');
}

const report = await measure();
const out = path.join(desktop, 'measurements');
fs.mkdirSync(out, { recursive: true });
fs.writeFileSync(path.join(out, `${label}.json`), JSON.stringify(report, null, 1) + '\n');
const text = markdown(report);
fs.writeFileSync(path.join(out, `${label}.md`), text + '\n');
console.log(`\n${text}\nWritten: measurements/${label}.json and measurements/${label}.md`);
process.exit(0);
