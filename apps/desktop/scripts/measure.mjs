#!/usr/bin/env node
// PERF-4, PERF-5 and PERF-6 in the app (SSH-152, SSH-181): builds the measurement build
// (`--features measure`, never shipped), starts it over a personal folder of its own with three
// servers on testing/docker's target, drives it as the smoke test does (Chrome DevTools Protocol
// for WebView2 on Windows, WebDriver through tauri-driver for WebKitGTK on Linux:
// `smoke/drivers.mjs`) and writes measurements/<label>.json and measurements/<label>.md. With
// `--out`, it also writes the figures for the release notes' table (`budgets.mjs report`).
//
//   node scripts/measure.mjs --label windows
//   xvfb-run -a node scripts/measure.mjs --skip-build --out perf-Linux.json   (the release workflow)
//
// Needs testing/docker up and its variables (SPELAION_TEST_SSH_TARGET, SPELAION_TEST_KEYS),
// Docker to write the flood file in the target's container and to read what the shell there
// says, and the machine left alone: the key presses are real and go to the window in front
// (the app stops pressing when its page loses the focus). On Linux it needs tauri-driver and
// WebKitWebDriver, as the smoke test does, and a display (a virtual one on a runner). About ten
// minutes, half of them PERF-4's.
//
// Options:
//   --label <name>          Name of the result files. Default: the platform.
//   --take-focus            On Windows, needed: the window comes to the front, the mouse clicks it
//                           and real keys are pressed, on the screen of whoever uses the
//                           computer (SSH-326). Without it the script says so and stops.
//   --out <file>            Also write the figures `budgets.mjs report` reads, to <file>.
//   --app <binary>          The measurement build. Default: target/release/spelaionssh-desktop.
//   --skip-build            Use the binary already built.
//   --driver <cdp|webdriver> Default: cdp on Windows, webdriver elsewhere.
//   --container <name>      The target's container. Default: spelaionssh-testing-target-1.
//   --sessions <n>          Sessions opened for PERF-4. Default: 40; 0 leaves PERF-4 out.
//   --starts <n>            Starts of the app PERF-4 is the mean of. Default: 3.
//   --highlight <on|off>    Floods with lines of a log, each its own, with words the highlighting
//                           rules find (SSH-306), and the rules on or off: run both to compare.
//                           `--out` says which, and `budgets.mjs report` shows them apart.
//                           Default: the plain flood, with no rules.
//   --bytes <n>             Size of the flood. Default: 104857600 (100 MB).
//   --repeat <n>            Times the visible flood runs. Default: 3.
//   --keys <n>              Key presses per latency run. Default: 200.
//   --port <n>              WebView2's debugging port, or tauri-driver's. Default: 9339 (CDP),
//                           4444 (WebDriver).
//   --tauri-driver <path>   tauri-driver. Default: tauri-driver, on PATH.
//   --native-driver <path>  WebKitWebDriver, when it is not on PATH.
//
// What it measures, as phase 0 did (spikes/terminal/scripts/measure.mjs), so the figures compare:
// - per-session (PERF-4): sessions whose terminal is 120 columns wide (the window is sized so,
//   where the driver can size it), each given more lines than its 2,000 of scrollback and more
//   bytes than the core's 1 MiB of recent output, then left idle. The memory of the app and its
//   webview's processes (`budgets.mjs`: private working set on Windows, proportional set size on
//   Linux) after every fifth session, and what one more adds: the slope over those readings, in
//   the mean of a few starts of the app. Phase 0 and the releases up to 0.11.1 took the memory
//   with ten sessions less the memory with one, which moved by 5 MB from run to run (SSH-393):
//   the first sessions also bring what the app takes only once (some 50 MB, never the same), and
//   the web engine's own memory settles somewhere else in each start. Their figures are higher,
//   and do not compare.
// - latency-idle (PERF-5): real key presses into a connected shell, timed from the press to
//   the key's bytes arriving in `terminal_input`, with nothing else running in the window.
// - flood (PERF-6): `cat` of the flood file in a session on screen, timed from Enter to the
//   session's end (`exit` after it), with the gaps between the page's animation frames.
// - latency-during-flood (PERF-6): the same key presses into a session while another session
//   of the window floods without end, in a tab behind, where its terminal parses but does not
//   draw; the frame gaps are recorded too.

import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { cdp, webdriver } from '../smoke/drivers.mjs';
import { measurementRefusal } from '../smoke/offscreen.mjs';
import { memoryOf, perExtraSession } from './budgets.mjs';

const desktop = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const root = path.resolve(desktop, '..', '..');
const windows = process.platform === 'win32';
const targetDir = process.env.CARGO_TARGET_DIR ?? path.join(root, 'target');

function parseArgs(argv) {
  const options = {};
  for (let i = 0; i < argv.length; i++) {
    const key = argv[i].replace(/^--/, '');
    options[key] = argv[i + 1] !== undefined && !argv[i + 1].startsWith('--') ? argv[++i] : '1';
  }
  return options;
}
const options = parseArgs(process.argv.slice(2));
const refused = measurementRefusal(
  'This takes over the computer for about ten minutes: its window comes to the front, the mouse clicks it and real keys are pressed',
  '--take-focus',
  options['take-focus'] !== undefined,
);
if (refused) {
  console.error(refused);
  process.exit(1);
}
const system = { win32: 'Windows', darwin: 'macOS', linux: 'Linux' }[process.platform] ?? process.platform;
const label = options.label ?? system.toLowerCase();
const binary = path.resolve(options.app ?? path.join(targetDir, 'release', windows ? 'spelaionssh-desktop.exe' : 'spelaionssh-desktop'));
const driverKind = options.driver ?? (windows ? 'cdp' : 'webdriver');
const container = options.container ?? 'spelaionssh-testing-target-1';
const sessionCount = Number(options.sessions ?? 40);
const startCount = Number(options.starts ?? 3);
const bytes = Number(options.bytes ?? 100 * 1024 * 1024);
const repeat = Number(options.repeat ?? 3);
const keyCount = Number(options.keys ?? 200);
const port = Number(options.port ?? (driverKind === 'cdp' ? 9339 : 4444));
const highlight = options.highlight ?? null;
if (highlight !== null && highlight !== 'on' && highlight !== 'off') throw new Error('--highlight is on or off');
const FLOOD_FILE = highlight === null ? '/tmp/spelaion-flood.txt' : '/tmp/spelaion-flood-log.txt';

/** PERF-4's terminal: 120 columns, more lines than the default scrollback of 2,000 and more
 *  bytes than the core's 1 MiB of recent output (9,000 lines of 120 bytes). */
const COLUMNS = 120;
const LINES = 9000;
/** Its memory is read each time this many sessions more are open, the first time with this many:
 *  by then the app has taken what it takes only once. */
const SESSIONS_A_READING = 5;
/** One saved server's sessions share a connection, and OpenSSH takes ten on one (`MaxSessions`):
 *  past them the app asks before it opens another (ADR-021). */
const SESSIONS_A_SERVER = 10;
if (sessionCount !== 0 && !(sessionCount >= 2 * SESSIONS_A_READING && startCount >= 1)) {
  throw new Error(`--sessions is 0, or at least ${2 * SESSIONS_A_READING}, and --starts at least 1`);
}
/** How long the window settles before its memory is read. Two seconds after the last output a
 *  reading gives the same slope as the median of three over five seconds (SSH-393). */
const SETTLE_MS = 2000;

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const log = (text) => console.log(`[${new Date().toISOString()}] ${String(text).trimEnd()}`);

function run(command, args, cwd) {
  console.log(`> ${command} ${args.join(' ')}`);
  const result = spawnSync(command, args, { cwd, stdio: 'inherit', shell: windows });
  if (result.status !== 0) throw new Error(`${command} failed`);
}

function output(command, args) {
  const result = spawnSync(command, args, { encoding: 'utf8', shell: false });
  return result.status === 0 ? result.stdout.trim() : null;
}

/** Runs `script` in the target's container, from a list of arguments (no shell on this side:
 *  cmd.exe would split the script of `sh -c` into words), and returns what it printed. */
function inTarget(script) {
  const done = spawnSync('docker', ['exec', container, 'sh', '-c', script], { encoding: 'utf8' });
  if (done.status !== 0) throw new Error(`in ${container}: ${script}: ${done.stderr || done.stdout}`);
  return done.stdout.trim();
}

/** Polls `probe` until it gives a value that is not undefined, or fails after `ms`. */
async function until(what, ms, probe) {
  const deadline = Date.now() + ms;
  while (Date.now() < deadline) {
    const value = await probe();
    if (value !== undefined) return value;
    await sleep(250);
  }
  throw new Error(`timed out waiting for ${what}`);
}

// ---------------------------------------------------------------- the personal folder

/** The server PERF-4's session `index` (from 1) opens on. */
const linesServer = (index) => `Lines ${String(Math.ceil(index / SESSIONS_A_SERVER)).padStart(2, '0')}`;
const SERVERS = ['Typing', 'Flood', ...new Set(Array.from({ length: sessionCount }, (_, i) => linesServer(i + 1)))];

function personalFolder() {
  const target = process.env.SPELAION_TEST_SSH_TARGET;
  const keysEnv = process.env.SPELAION_TEST_KEYS;
  if (!target || !keysEnv) throw new Error('SPELAION_TEST_SSH_TARGET and SPELAION_TEST_KEYS are needed: load testing/docker/test.env');
  const keys = path.resolve(root, keysEnv);
  const [host, portText] = [target.slice(0, target.lastIndexOf(':')), target.slice(target.lastIndexOf(':') + 1)];
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'spelaionssh-measure-'));
  const personal = path.join(dir, 'personal');
  const identity = path.join(keys, 'id_ed25519').replaceAll('\\', '/');
  fs.mkdirSync(path.join(personal, 'servers'), { recursive: true });
  for (const name of SERVERS) {
    fs.writeFileSync(
      path.join(personal, 'servers', `${name.toLowerCase().replaceAll(' ', '-')}.toml`),
      `schema_version = 1\nname = "${name}"\nhost = "${host}"\nport = ${portText}\nuser = "spelaion"\nauth = ["key"]\nidentity_file = '${identity}'\n`,
    );
  }
  const hostKey = fs.readFileSync(path.join(keys, 'hostkeys', 'target', 'ssh_host_ed25519_key.pub'), 'utf8').split(/\s+/).slice(0, 2).join(' ');
  const name = portText === '22' ? host : `[${host}]:${portText}`;
  fs.writeFileSync(path.join(personal, 'known_hosts'), `${name} ${hostKey}\n`);
  if (highlight === 'on') {
    const rules = [
      ['error', 'word', 'ERROR', 'red'],
      ['failed', 'word', 'FAILED', 'red'],
      ['warn', 'word', 'WARN', 'amber'],
      ['info', 'word', 'INFO', 'blue'],
      ['times', 'pattern', '\\b\\d+ ms\\b', 'green'],
    ].map(([id, kind, text, tone]) => `\n[[terminal.highlight_rules]]\nid = "${id}"\ntext = '${text}'\nkind = "${kind}"\ntone = "${tone}"\non = true\n`);
    fs.mkdirSync(path.join(personal, 'ssh'), { recursive: true });
    fs.writeFileSync(path.join(personal, 'ssh', 'settings.toml'), `schema_version = 1\n${rules.join('')}`);
  }
  return { top: dir, personal, data: path.join(dir, 'data') };
}

/** The flood file in the target's container: lines of 79 printable characters. */
function floodFile() {
  const line = 'The quick brown fox jumps over the lazy dog 0123456789 ABCDEFGHIJKLMNOPQRSTUVWXY';
  // A log's lines are each their own, so no line's matches are known from the one before.
  const lines =
    highlight === null
      ? `yes '${line.slice(0, 79)}'`
      : `awk 'BEGIN { for (n = 0; n < ${Math.ceil(bytes / 80)}; n++) printf "%010d WARN slow request, %06d ms; ERROR 503 from GET /api/v1/orders; INFO retry  \\n", n, n % 1000000 }'`;
  const made = inTarget(`test "$(stat -c %s ${FLOOD_FILE} 2>/dev/null)" = "${bytes}" || ${lines} | head -c ${bytes} > ${FLOOD_FILE}; stat -c %s ${FLOOD_FILE}`);
  if (made !== String(bytes)) throw new Error(`the flood file in ${container} has ${made} bytes, not ${bytes}`);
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

/** The app's process, or null: the one running `binary` (tauri-driver starts it on Linux, so
 *  it is not a child of this script). */
function runningApp() {
  if (windows) {
    const literal = binary.replaceAll("'", "''");
    const found = output('powershell', [
      '-NoProfile',
      '-Command',
      `(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -eq '${literal}' } | Select-Object -First 1).ProcessId`,
    ]);
    if (found) return Number(found);
  } else {
    const real = fs.realpathSync(binary);
    for (const entry of fs.readdirSync('/proc')) {
      if (!/^\d+$/.test(entry)) continue;
      try {
        if (fs.readlinkSync(`/proc/${entry}/exe`) === real) return Number(entry);
      } catch {
        // Not ours to read, or gone.
      }
    }
  }
  return null;
}

function appPid() {
  const pid = runningApp();
  if (pid === null) throw new Error(`no running process of ${binary}`);
  return pid;
}

/** The memory of the app and its webview's processes. */
const appMemory = (pid) => memoryOf(pid).reduce((sum, process) => sum + process.bytes, 0);

// ---------------------------------------------------------------- the app

const INVOKE = 'window.__TAURI_INTERNALS__.invoke';

async function waitFor(page, what, expression, timeoutMs = 30000) {
  return until(what, timeoutMs, async () => (await page.evaluate(expression)) || undefined);
}

/** Opens server `name` from the tree in a new tab and waits until it is connected. */
async function open(page, name) {
  const before = await page.evaluate(`${INVOKE}('list_sessions').then((s) => s.map((x) => x.session))`);
  await page.evaluate(`(() => {
    const row = [...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.trim().startsWith(${JSON.stringify(name)}));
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

/** Types `command` into the terminal on screen, followed by `touch` of a file of its own in
 *  the target, and waits until the file is there: the command has ended on the server. */
async function runInTerminal(page, command, what, timeoutMs = 120000) {
  const flag = `/tmp/spelaion-measure-${process.pid}-${Date.now()}`;
  await typeLine(page, `${command}; touch ${flag}`);
  await until(what, timeoutMs, () => (inTarget(`test -f ${flag} && echo yes || true`) === 'yes' ? true : undefined));
  inTarget(`rm -f ${flag}`);
}

/** The size the server sees for the terminal on screen: `stty size`, read back through Docker. */
async function terminalSize(page) {
  const file = `/tmp/spelaion-measure-size-${process.pid}`;
  inTarget(`rm -f ${file}`);
  await runInTerminal(page, `stty size > ${file}`, "the terminal's size");
  const [rows, columns] = inTarget(`cat ${file}`).split(/\s+/).map(Number);
  inTarget(`rm -f ${file}`);
  return { rows, columns };
}

/** Sizes the window until the terminal on screen is `COLUMNS` wide, where the driver can size
 *  it; the size it ends with either way. */
async function toColumns(page) {
  let size = await terminalSize(page);
  for (let attempt = 0; attempt < 4 && size.columns !== COLUMNS; attempt++) {
    const window = await page.windowSize();
    if (!window) break;
    const cellWidth = await page.evaluate(
      `document.querySelector('.tab-panel:not([hidden]) .xterm-screen').getBoundingClientRect().width / ${size.columns} * window.devicePixelRatio`,
    );
    const width = Math.round(window.width + (COLUMNS - size.columns) * cellWidth + cellWidth / 2);
    await page.resizeWindow(width, window.height);
    log(`the terminal was ${size.columns} columns: the window is now ${width} pixels wide`);
    await sleep(1500);
    size = await terminalSize(page);
  }
  return size;
}

async function activate(page, name) {
  await page.evaluate(`(() => {
    const tab = [...document.querySelectorAll('[role="tab"]')].filter((e) => e.innerText.trim().startsWith(${JSON.stringify(name)})).pop();
    tab.click();
  })()`);
  await sleep(500);
}

const close = (page, session) => page.evaluate(`${INVOKE}('close_session', { session: ${session} })`);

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
  // In batches of ten seconds: a call the driver waits longer than twenty for has failed
  // (`drivers.mjs`).
  const all = { latenciesMs: [], lost: 0, stopped: null };
  for (let left = keyCount; left > 0 && !all.stopped; left -= 100) {
    const some = await page.evaluate(`${INVOKE}('measure_keys', { count: ${Math.min(left, 100)}, minGapMs: 60, maxGapMs: 140 })`);
    all.latenciesMs.push(...some.latenciesMs);
    all.lost += some.lost;
    all.stopped = some.stopped;
  }
  return all;
}

function summary(values) {
  if (!values || values.length === 0) return { n: 0 };
  const sorted = [...values].sort((a, b) => a - b);
  const at = (q) => sorted[Math.min(sorted.length - 1, Math.floor(q * sorted.length))];
  return { n: sorted.length, p50: at(0.5), p95: at(0.95), p99: at(0.99), max: sorted[sorted.length - 1] };
}
const frameStats = (gaps) => ({ ...summary(gaps), over100ms: gaps.filter((gap) => gap > 100).length });

// ---------------------------------------------------------------- the runs

/** PERF-4, in one start of the app: its memory each time `SESSIONS_A_READING` more sessions are
 *  open, all at `COLUMNS` columns with their scrollback and the core's recent output full. */
async function sessionMemory(page) {
  const pid = appPid();
  const sessions = [];
  const readings = [];
  let size;
  for (let index = 1; index <= sessionCount; index++) {
    sessions.push(await open(page, linesServer(index)));
    await sleep(1000);
    // `yes` of 119 characters and the line's end: each line one row of 120 columns.
    await runInTerminal(page, `yes "$(printf '%119s' '' | tr ' ' x)" | head -n ${LINES}`, `session ${index}'s lines`);
    if (index === 1) {
      size = await toColumns(page);
      log(`the terminal is ${size.columns} columns by ${size.rows} rows`);
    }
    if (index % SESSIONS_A_READING !== 0) continue;
    await sleep(SETTLE_MS);
    readings.push({ sessions: index, bytes: appMemory(pid) });
    log(`${index} sessions: ${(readings.at(-1).bytes / 1e6).toFixed(1)} MB`);
  }
  // With one still connected, the window asks before it closes (`closeQuestion`).
  for (const session of sessions) await close(page, session);
  return { ...size, readings };
}

/** PERF-4: what each idle session adds, over `startCount` starts of the app. */
async function perSession() {
  const starts = [];
  for (let index = 1; index <= startCount; index++) {
    log(`== per-session, start ${index}/${startCount}`);
    starts.push(await withApp(sessionMemory));
  }
  const { perStart, bytes: perExtraBytes } = perExtraSession(starts.map((start) => start.readings));
  log(`${(perExtraBytes / 1e6).toFixed(2)} MB each session (${perStart.map((each) => (each / 1e6).toFixed(2)).join(', ')} in each start)`);
  // The widths are the same in every start, or the one that is not `COLUMNS` is the one to say.
  const { columns, rows } = starts.find((start) => start.columns !== COLUMNS) ?? starts[0];
  return {
    from: starts[0].readings[0].sessions,
    to: starts[0].readings.at(-1).sessions,
    columns,
    rows,
    lines: LINES,
    starts: starts.map((start, index) => ({ readings: start.readings, perExtraBytes: perStart[index] })),
    perExtraBytes,
  };
}

/** Waits for the app to end once its driver has let it go, and ends it if it does not: 3 of 60
 *  starts on the runner were still there after 10 s, their sessions closed (SSH-393). */
async function endApp() {
  const ended = () => (runningApp() === null ? true : undefined);
  try {
    await until('the app to end', 10000, ended);
  } catch {
    log('the app was still running 10 s after its window was closed: ending it');
    const left = runningApp();
    if (left !== null) process.kill(left, 'SIGKILL');
    await until('the app to end, killed', 10000, ended);
  }
}

/** Starts the app over a personal folder of its own, gives `run` its page once the tree is there,
 *  and ends it. */
async function withApp(run) {
  // The memory read is that of the only process of `binary`: never one still ending.
  await until(`every process of ${binary} to end`, 30000, () => (runningApp() === null ? true : undefined));
  const dirs = personalFolder();
  const env = {
    ...process.env,
    SPELAION_USER_DIR: dirs.personal,
    // Never the AI clients' files of whoever measures (SSH-300).
    SPELAION_MCP_CLIENTS_HOME: path.join(dirs.data, 'ai-clients'),
    // A WebView2 profile of its own, as the smoke test has.
    WEBVIEW2_USER_DATA_FOLDER: dirs.data,
    XDG_DATA_HOME: dirs.data,
  };
  const driver =
    driverKind === 'cdp'
      ? await cdp({ app: binary, env, port, log })
      : await webdriver({
          app: binary,
          env,
          port,
          tauriDriver: options['tauri-driver'] ?? 'tauri-driver',
          nativeDriver: options['native-driver'],
          log,
          // 200 key presses take about half a minute, and each lost one a second more.
          scriptTimeoutMs: 600000,
        });
  try {
    await waitFor(driver, 'the tree', `document.querySelectorAll('[role=treeitem]').length >= ${SERVERS.length}`);
    return await run(driver);
  } catch (error) {
    await driver.screenshot(path.join(desktop, 'measurements', `${label}-failed.png`)).catch(() => {});
    throw error;
  } finally {
    await driver.quit().catch(() => {});
    await endApp();
    fs.rmSync(dirs.top, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
  }
}

async function measure() {
  if (!options['skip-build']) {
    run('npm', ['run', 'build'], desktop);
    run('cargo', ['build', '--release', '-p', 'spelaionssh-desktop', '--features', 'measure,tauri/custom-protocol'], root);
  }
  if (!fs.existsSync(binary)) throw new Error(`no binary at ${binary}`);
  floodFile();
  const report = { label, system, date: new Date().toISOString(), host: machine(), bytes, results: {} };
  if (sessionCount > 0) report.results.perSession = await perSession();
  await withApp(async (page) => {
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
    report.driver = page.name;

    log('== latency-idle');
    const typing = await open(page, 'Typing');
    await sleep(1500);
    const idle = await keys(page);
    report.results.latencyIdle = { pressToInputMs: summary(idle.latenciesMs), lost: idle.lost, stopped: idle.stopped };
    log(`keys: ${JSON.stringify(report.results.latencyIdle)}`);

    report.results.flood = [];
    for (let index = 1; index <= repeat; index++) {
      log(`== flood ${index}/${repeat}`);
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
      log(`flood ${index}: ${JSON.stringify(report.results.flood.at(-1))}`);
      await close(page, session);
      await sleep(2000);
    }

    log('== latency-during-flood');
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
    log(`keys during the flood: ${JSON.stringify(report.results.latencyDuringFlood)}`);
    await close(page, flooding);
    await close(page, typing);
  });
  return report;
}

const fmt = (value, digits = 1) => (typeof value === 'number' && Number.isFinite(value) ? value.toFixed(digits) : 'n/a');

/** Every start's memory at each number of sessions, and its slope. */
function sessionTable(per) {
  const counts = per.starts[0].readings.map((reading) => reading.sessions);
  return [
    `| Start | ${counts.map((count) => `MB with ${count}`).join(' | ')} | MB each |`,
    `|---|${counts.map(() => '---|').join('')}---|`,
    ...per.starts.map((start, i) => `| ${i + 1} | ${start.readings.map((reading) => fmt(reading.bytes / 1e6)).join(' | ')} | ${fmt(start.perExtraBytes / 1e6, 2)} |`),
  ];
}

function markdown(report) {
  const r = report.results;
  const row = (title, s) => `| ${title} | ${s?.n ?? 0} | ${fmt(s?.p50, 2)} | ${fmt(s?.p95, 2)} | ${fmt(s?.p99, 2)} | ${fmt(s?.max, 2)} |`;
  const per = r.perSession;
  const lines = [
    `# PERF-4, PERF-5 and PERF-6 in the app: ${report.label}`,
    '',
    `- Date: ${report.date}`,
    `- System: ${report.host.os}`,
    `- CPU: ${report.host.cpu}; RAM ${report.host.ramGb} GB; GPU: ${report.host.gpu ?? 'n/a'}`,
    `- Webview: ${report.webview}; device pixel ratio ${report.devicePixelRatio}; driven over ${report.driver}`,
    `- Renderer: ${report.renderer}`,
    `- Before the run: CPU ${fmt(report.host.cpuBusyPercentBefore)} % busy; ${report.host.buildProcessesBefore ?? 'n/a'} build processes (cargo, rustc, node, link, cl); ${report.host.dockerContainers ?? 'n/a'} containers running`,
    `- Flood: ${fmt(report.bytes / 2 ** 20, 0)} MB of ${highlight === null ? 'plain lines' : `a log's lines, with the highlighting rules ${highlight}`}, \`cat\` on testing/docker's target over SSH`,
    '',
    '## Memory per extra idle session (PERF-4)',
    '',
    per
      ? `From ${per.from} to ${per.to} sessions of ${per.columns} columns by ${per.rows} rows, each given ${per.lines} lines (its 2,000 of scrollback and the core's 1 MiB of recent output full): **${fmt(per.perExtraBytes / 1e6, 2)} MB** each, the mean of ${per.starts.length} starts of the app.`
      : 'Not measured.',
    ...(per ? ['', ...sessionTable(per)] : []),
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

const out = path.join(desktop, 'measurements');
fs.mkdirSync(out, { recursive: true });
const report = await measure();
fs.writeFileSync(path.join(out, `${label}.json`), JSON.stringify(report, null, 1) + '\n');
const text = markdown(report);
fs.writeFileSync(path.join(out, `${label}.md`), text + '\n');
console.log(`\n${text}\nWritten: measurements/${label}.json and measurements/${label}.md`);
if (options.out) {
  const { perSession: per, latencyIdle, flood, latencyDuringFlood } = report.results;
  const figures = { system, date: report.date, highlight, perSession: per, latencyIdle, flood, latencyDuringFlood };
  fs.writeFileSync(options.out, `${JSON.stringify({ measure: figures }, null, 2)}\n`);
  console.log(`Written: ${options.out}`);
}
process.exit(0);
