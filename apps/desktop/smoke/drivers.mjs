// The two ways the smoke test drives the built app (SSH-26): Chrome DevTools Protocol for
// WebView2 on Windows, WebDriver (tauri-driver over WebKitWebDriver) on Linux. Both give the
// same few operations; everything else is JavaScript evaluated in the page (`page.mjs`).
//
// - `evaluate(expression)`: the value of a JavaScript expression in the page (a promise is
//   awaited), as JSON.
// - `typeInto(selector, text)`: real keystrokes into the element, as a person types.
// - `pressEnter(selector)`: the Enter key in the element.
// - `pressKey(selector, key, { shift, ctrl })`: a key that moves the focus, or Escape, pressed
//   in the element as a person presses it (Tab moves the focus and Escape closes a dialog, as
//   the browser does): one of `KEYS`.
// - `pressCharacter(selector, character)`: one printable key typed in an element that is not a
//   text field (a file list's type-ahead), as key events: `typeInto` inserts text, which a
//   list never sees.
// - `screenshot(file)`: a PNG of the window.
// - `switchTo(label)`: drive the app's window `label` from now on (`main`, `window-1`…): the
//   one whose page says so, waited for while it opens (SSH-41).
// - `evaluateIn(label, expression)`: `evaluate` in another window, without driving it.
// - `alive()`: whether what drives the app still runs (it may outlive the app on WebDriver).
// - `ended()`: whether the app itself has ended (SSH-46).
// - `killApp()`: ends the app at once, as a crash would: nothing of it runs its exit.
// - `killPage(label)`: the page of the window `label`, the one opened last, never answers again;
//   the window and the app stay (SSH-414). Nothing drives that window afterwards. Its process ends.
//   Over WebDriver, where that would end the whole session, it does only with the last window's
//   page: with others open it is stopped, which to the app is the same silence.
// - `askToClose(title)`: the system's own request to close the window titled `title`, which does
//   not go through its page (`system-close.mjs`).
// - `quit()`: ends the session and the app.
// - `windowSize()` and `resizeWindow(width, height)`: the outer size of the window driven, in
//   pixels, and setting it; `null` and `false` where the driver cannot (CDP: WebView2 has no
//   such command). For the measurement of PERF-4 at 120 columns (scripts/measure.mjs, SSH-181).
// - `viewport(size)`: gives the page `{ width, height }`, smaller than the window may be, as a zoom
//   does, and `null` its own again; `false` where the driver cannot (WebDriver, SSH-375).
import { execFileSync, spawn } from "node:child_process";
import { existsSync, readdirSync, readFileSync, readlinkSync, realpathSync, writeFileSync } from "node:fs";
import { connect as connectTo } from "node:net";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { isOffScreen } from "./offscreen.mjs";
import { askToClose } from "./system-close.mjs";

/** The keys `pressKey` presses: the CDP virtual key code and the WebDriver code of each. */
const KEYS = {
  Tab: { code: 9, webdriver: "" },
  ArrowUp: { code: 38, webdriver: "" },
  ArrowDown: { code: 40, webdriver: "" },
  ArrowLeft: { code: 37, webdriver: "" },
  ArrowRight: { code: 39, webdriver: "" },
  Home: { code: 36, webdriver: "" },
  End: { code: 35, webdriver: "" },
  F6: { code: 117, webdriver: "" },
  Escape: { code: 27, webdriver: "" },
  F10: { code: 121, webdriver: "" },
};

/** Sends keys or text (`send`) and waits for the answer, which WebView2 gives once the page has
 *  handled them. On a Windows runner, right after a tab moved back and its window closed,
 *  WebView2 sometimes holds `Input.insertText` (SSH-287: 2 runs in 5): the window is visible,
 *  focused and drawing frames, the page answers every other call, and the text goes through
 *  only when a screenshot is taken (20 s later in run 50481348942, when the failure's own
 *  screenshot was). Key events sent there instead were never held (6 runs in 6). So a call
 *  still unanswered after `screenshotAfterMs` gets one screenshot (`takeScreenshot`) and is waited for as
 *  before. The keys are never sent again: nothing is typed twice. */
export async function inputAnswered(what, send, takeScreenshot, log, screenshotAfterMs = 3_000) {
  const answer = send();
  const stop = new AbortController();
  const held = await Promise.race([
    answer.then(
      () => false,
      () => false,
    ),
    sleep(screenshotAfterMs, true, { signal: stop.signal }).catch(() => false),
  ]);
  stop.abort();
  if (!held) return answer;
  log(`${what} unanswered after ${screenshotAfterMs} ms: a screenshot taken for the page`);
  await takeScreenshot().catch((error) => log(`the screenshot failed: ${error.message}`));
  const result = await answer;
  log(`${what} answered after the screenshot`);
  return result;
}

/** The CDP calls sent and not answered yet, over any number of connections. `listen(socket)` reads
 *  the socket's answers; `call(socket, method, params)` sends one and waits for its answer. A call
 *  that never answers fails, saying which, rather than holding the test; one whose connection
 *  closes fails at once: a window's page closes it as the window goes, and waiting the whole time
 *  for it held each step that closes a window (SSH-326). */
export function cdpCalls(timeoutMs = 20_000) {
  let id = 0;
  const pending = new Map();
  const settle = (key) => {
    const waiting = pending.get(key);
    if (!waiting) return undefined;
    pending.delete(key);
    clearTimeout(waiting.timer);
    return waiting;
  };
  return {
    listen(socket) {
      socket.addEventListener("message", (event) => {
        const message = JSON.parse(event.data);
        const waiting = settle(message.id);
        if (!waiting) return;
        if (message.error) waiting.reject(new Error(JSON.stringify(message.error)));
        else waiting.resolve(message.result);
      });
      socket.addEventListener("close", () => {
        for (const [key, waiting] of [...pending]) {
          if (waiting.socket === socket) settle(key).reject(new Error(`CDP ${waiting.method}: the page closed its connection`));
        }
      });
    },
    call(socket, method, params = {}) {
      return new Promise((resolve, reject) => {
        // A closed socket drops what it is sent, and says nothing more.
        if (socket.readyState !== WebSocket.OPEN) {
          reject(new Error(`CDP ${method}: the page's connection is closed`));
          return;
        }
        const key = ++id;
        const timer = setTimeout(() => settle(key)?.reject(new Error(`CDP ${method} did not answer`)), timeoutMs);
        pending.set(key, { socket, method, resolve, reject, timer });
        socket.send(JSON.stringify({ id: key, method, params }));
      });
    },
  };
}

/** Polls `probe` until it returns a value that is not undefined, or fails after `ms`. */
async function until(what, ms, probe) {
  const deadline = Date.now() + ms;
  let last;
  while (Date.now() < deadline) {
    try {
      const value = await probe();
      if (value !== undefined) return value;
    } catch (error) {
      last = error;
    }
    await sleep(250);
  }
  throw new Error(`timed out waiting for ${what}${last ? `: ${last.message}` : ""}`);
}

/** The processes that run the program `app`, on Linux, where WebKitWebDriver starts the app and the
 *  tests know only its path. One that has ended and waits for its parent to notice does not count. */
export function processesOf(app) {
  const program = realpathSync(app);
  return readdirSync("/proc")
    .filter((entry) => /^\d+$/.test(entry))
    .filter((pid) => {
      try {
        return readlinkSync(`/proc/${pid}/exe`) === program;
      } catch {
        return false; // Not ours to read, or gone.
      }
    })
    .map(Number);
}

/** The processes that draw the pages of the processes `apps`, on Linux, in the order they started:
 *  one per window, each a child of the app (WebKitGTK). Not one that `killPage` stopped. */
function pagesOf(apps) {
  return readdirSync("/proc")
    .filter((entry) => /^\d+$/.test(entry))
    .flatMap((pid) => {
      try {
        const stat = readFileSync(`/proc/${pid}/stat`, "utf8");
        // After the name, in brackets, which may hold a space: the state, the parent, and the start 20th.
        const [state, parent, ...rest] = stat.slice(stat.lastIndexOf(")") + 2).split(" ");
        return stat.includes("(WebKitWebProces") && state !== "T" && apps.includes(Number(parent)) ? [{ pid: Number(pid), started: Number(rest[17]) }] : [];
      } catch {
        return []; // Gone.
      }
    })
    .sort((a, b) => a.started - b.started)
    .map(({ pid }) => pid);
}

/** Opens the debugging connection of the page `target`. Node says nothing of why a WebSocket did
 *  not open, so a plain connection to the same place is asked: on Windows it says when the
 *  computer has no port left to connect from (SSH-419). */
export async function openPage(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  const opened = await new Promise((resolve) => {
    socket.addEventListener("open", () => resolve(true), { once: true });
    socket.addEventListener("error", () => resolve(false), { once: true });
  });
  if (opened) return socket;
  const { hostname, port } = new URL(target.webSocketDebuggerUrl);
  const why = await new Promise((resolve) => {
    const plain = connectTo({ host: hostname, port: Number(port) });
    const end = (reason) => {
      plain.destroy();
      resolve(reason);
    };
    plain.setTimeout(2_000, () => end("nothing answers there"));
    plain.once("connect", () => end("the browser takes connections, and refused or dropped this one"));
    plain.once("error", (error) => end(error.message));
  });
  throw new Error(`could not connect to the page ${target.url} at ${target.webSocketDebuggerUrl}: ${why}`);
}

/** What the system shows when WebView2's debugging port never answers: its processes, the
 *  ports listening, how many are waiting to be free, and the port its profile says it opened. */
function diagnose(port, env, log) {
  const run = (command, args) => {
    try {
      return execFileSync(command, args, { encoding: "utf8", timeout: 20_000, windowsHide: true });
    } catch (error) {
      return String(error);
    }
  };
  log(
    `WebView2 processes:\n${run("powershell", [
      "-NoProfile",
      "-Command",
      "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | Where-Object { $_.CommandLine -notlike '*--type=*' } | ForEach-Object { $_.CommandLine }",
    ])}`,
  );
  for (const key of ["HKLM\\SOFTWARE\\Policies\\Microsoft\\Edge", "HKCU\\SOFTWARE\\Policies\\Microsoft\\Edge"]) {
    log(`policies ${key}:\n${run("reg", ["query", key, "/s"])}`);
  }
  const connections = run("netstat", ["-ano", "-p", "tcp"]).split("\n");
  log(`listening:\n${connections.filter((l) => l.includes("LISTENING")).join("\n")}`);
  log(`ports closed a moment ago, which Windows keeps for two minutes: ${connections.filter((l) => l.includes("TIME_WAIT")).length}`);
  const profile = env.WEBVIEW2_USER_DATA_FOLDER;
  if (profile) {
    for (const file of [join(profile, "DevToolsActivePort"), join(profile, "EBWebView", "DevToolsActivePort")]) {
      if (existsSync(file)) log(`${file}: ${readFileSync(file, "utf8")}`);
    }
    log(`profile ${profile}: ${existsSync(profile) ? readdirSync(profile).join(", ") : "absent"}`);
  }
  log(`asked for port ${port}`);
  // The whole screen, where the page cannot be reached to take its own.
  if (process.platform === "win32" && env.SMOKE_SCREEN_FILE) {
    const script = `Add-Type -AssemblyName System.Windows.Forms,System.Drawing;
      $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds;
      $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height;
      [System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size);
      $i.Save('${env.SMOKE_SCREEN_FILE.replaceAll("'", "''")}')`;
    log(`screen: ${run("powershell", ["-NoProfile", "-Command", script]) || env.SMOKE_SCREEN_FILE}`);
  }
}

/** WebView2 over CDP: the app is started with a remote debugging port of its own. With its windows
 *  off the screen (`offscreen.mjs`, SSH-326) none has the system's focus: the window driven is told
 *  it has it, as the one in front would. The app has `startMs` to show its page and to be connected
 *  to; without a driver to give, it is ended. */
export async function cdp({ app, env, port, log, startMs = 150_000 }) {
  // Every window's page, as the debugging port lists them.
  const pages = async () => {
    for (const host of ["127.0.0.1", "[::1]"]) {
      try {
        const listed = await (await fetch(`http://${host}:${port}/json`)).json();
        return listed.filter((p) => p.type === "page" && !p.url.startsWith("devtools:"));
      } catch {
        // Not this address.
      }
    }
    return [];
  };
  /** What answers on the port before the app starts, or `null`. */
  async function listening() {
    for (const host of ["127.0.0.1", "[::1]"]) {
      try {
        const listed = await (await fetch(`http://${host}:${port}/json/version`, { signal: AbortSignal.timeout(2_000) })).json();
        return listed.Browser ?? "a debugging port";
      } catch {
        // Nothing there.
      }
    }
    return null;
  }
  // Something already answers on the port: another copy of the app (another session's smoke,
  // built with the same port) would be the one driven, its windows clicked and closed. Seen with
  // several worktrees running the smoke at once; each needs a port of its own (SMOKE_CDP_PORT,
  // at the build and at the run). A restart's earlier app may hold it a moment after it ended
  // (WebView2's processes end after the app's), so it is given 10 s to let go.
  let answering = await listening();
  for (const deadline = Date.now() + 10_000; answering !== null && Date.now() < deadline; ) {
    await new Promise((done) => setTimeout(done, 500));
    answering = await listening();
  }
  if (answering !== null) {
    throw new Error(
      `port ${port} already answers (${answering}): another app's WebView2 would be driven. ` +
        "Build and run with a free SMOKE_CDP_PORT (scripts/full-smoke.ps1 picks one).",
    );
  }
  const offScreen = isOffScreen(env);
  const child = spawn(app, [], {
    // The debug build is a console program: started from a program with no console it would open
    // one on the screen, and so would each program it starts. They get one that is not shown.
    windowsHide: offScreen,
    env: {
      ...env,
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${port} --remote-debugging-address=127.0.0.1`,
    },
    stdio: ["ignore", "pipe", "pipe"],
  });
  child.stdout.on("data", (d) => log(`app: ${d}`));
  child.stderr.on("data", (d) => log(`app: ${d}`));
  const exited = new Promise((resolve) =>
    child.on("exit", (code) => {
      log(`the app exited with ${code}`);
      resolve(code);
    }),
  );
  const { listen, call: callOn } = cdpCalls();
  const LABEL = "window.__TAURI_INTERNALS__.metadata.currentWindow.label";
  const connect = async (target) => {
    const socket = await openPage(target);
    listen(socket);
    return socket;
  };
  /** Drives the page `socket` is connected to from now on. */
  const drive = async (socket) => {
    if (offScreen) await callOn(socket, "Emulation.setFocusEmulationEnabled", { enabled: true });
    return socket;
  };
  let page;
  let ws;
  try {
    // The page is listed over a connection that was open already, and driven over a new one. When
    // another program has just used up the computer's ports, Windows refuses new ones until some
    // are free, two minutes at most (SSH-419): it is tried again, with the pages listed again.
    [page, ws] = await until("the app's page over CDP", startMs, async () => {
      const [first] = await pages();
      return first && [first, await connect(first)];
    });
    await drive(ws);
  } catch (error) {
    diagnose(port, env, log);
    // Nobody else ends it: whoever asked for a driver got none.
    child.kill();
    await Promise.race([exited, sleep(5000)]);
    throw error;
  }
  /** The pages `killPage` ended: still listed while their window is there, and never answering. */
  const killed = new Set();
  /** The page of the window `label`, on a connection of its own, or `undefined`. */
  const windowPage = async (label) => {
    for (const target of await pages()) {
      if (killed.has(target.id)) continue;
      const socket = await connect(target);
      const found = await callOn(socket, "Runtime.evaluate", { expression: LABEL, returnByValue: true }).catch(() => null);
      if (found?.result?.value === label) return { target, socket };
      socket.close();
    }
    return undefined;
  };
  const call = (method, params = {}) => callOn(ws, method, params);
  const input = (method, params) =>
    inputAnswered(`CDP ${method}`, () => call(method, params), () => call("Page.captureScreenshot", { format: "png" }), log);
  const focus = async (selector) => {
    const found = await call("Runtime.evaluate", {
      expression: `(() => { const e = document.querySelector(${JSON.stringify(selector)}); if (!e) return false; e.focus(); return true; })()`,
      returnByValue: true,
    });
    if (!found.result.value) throw new Error(`no element ${selector}`);
  };
  return {
    name: "CDP (WebView2)",
    async evaluate(expression) {
      const result = await call("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
      if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
      return result.result.value;
    },
    async typeInto(selector, text) {
      await focus(selector);
      await input("Input.insertText", { text });
    },
    async pressEnter(selector) {
      await focus(selector);
      for (const type of ["keyDown", "keyUp"]) {
        await input("Input.dispatchKeyEvent", {
          type,
          key: "Enter",
          code: "Enter",
          windowsVirtualKeyCode: 13,
          text: type === "keyDown" ? "\r" : undefined,
        });
      }
    },
    async pressKey(selector, key, { shift = false, ctrl = false } = {}) {
      const { code } = KEYS[key];
      await focus(selector);
      for (const type of ["rawKeyDown", "keyUp"]) {
        await input("Input.dispatchKeyEvent", { type, key, code: key, windowsVirtualKeyCode: code, modifiers: (ctrl ? 2 : 0) | (shift ? 8 : 0) });
      }
    },
    async pressCharacter(selector, character) {
      // A letter's key code is its capital's; its text makes the keydown a character's.
      const upper = character.toUpperCase();
      const letter = /^[A-Z]$/.test(upper);
      await focus(selector);
      for (const type of ["keyDown", "keyUp"]) {
        await input("Input.dispatchKeyEvent", {
          type,
          key: character,
          code: letter ? `Key${upper}` : "",
          windowsVirtualKeyCode: letter ? upper.charCodeAt(0) : 0,
          text: type === "keyDown" ? character : undefined,
          modifiers: character !== character.toLowerCase() ? 8 : 0,
        });
      }
    },
    async screenshot(file) {
      const result = await call("Page.captureScreenshot", { format: "png" });
      writeFileSync(file, Buffer.from(result.data, "base64"));
    },
    async windowSize() {
      return null;
    },
    async viewport(size) {
      if (size === null) await call("Emulation.clearDeviceMetricsOverride");
      else await call("Emulation.setDeviceMetricsOverride", { ...size, deviceScaleFactor: 0, mobile: false });
      return true;
    },
    async resizeWindow() {
      return false;
    },
    async switchTo(label) {
      const found = await until(`the window "${label}" over CDP`, 30_000, () => windowPage(label));
      ws.close();
      ws = await drive(found.socket);
      page = found.target;
      log(`driving the window "${label}"`);
    },
    async evaluateIn(label, expression) {
      const found = await until(`the window "${label}" over CDP`, 30_000, () => windowPage(label));
      try {
        const result = await callOn(found.socket, "Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
        if (result.exceptionDetails) throw new Error(result.exceptionDetails.exception?.description ?? result.exceptionDetails.text);
        return result.result.value;
      } finally {
        found.socket.close();
      }
    },
    async killPage(label) {
      const { target, socket } = await until(`the window "${label}" over CDP`, 30_000, () => windowPage(label));
      const crashed = new Promise((resolve) =>
        socket.addEventListener("message", (event) => {
          if (JSON.parse(event.data).method === "Inspector.targetCrashed") resolve(true);
        }),
      );
      await callOn(socket, "Inspector.enable");
      killed.add(target.id);
      // Its answer never comes: the process that would give it is the one that ends.
      callOn(socket, "Page.crash").catch(() => {});
      const told = await Promise.race([crashed, sleep(10_000, false)]);
      socket.close();
      if (!told) throw new Error(`the page of the window "${label}" did not crash`);
      log(`ended the page of the window "${label}"`);
    },
    askToClose: async (title) => askToClose(title, { pid: child.pid }),
    alive: () => child.exitCode === null,
    // A child killed by a signal keeps `exitCode` null and has a `signalCode` instead.
    ended: async () => child.exitCode !== null || child.signalCode !== null,
    async killApp() {
      // TerminateProcess on Windows, SIGKILL elsewhere: no exit handler of the app runs.
      child.kill("SIGKILL");
      await Promise.race([exited, sleep(5000)]);
    },
    async quit() {
      ws.close();
      child.kill();
      await Promise.race([exited, sleep(5000)]);
    },
  };
}

/** WebKitWebDriver through tauri-driver, started here with `env` so that the app, which it
 *  starts, inherits it. `nativeDriver` is WebKitWebDriver's path when it is not on PATH.
 *  `scriptTimeoutMs`, when given, replaces WebDriver's 30 s for one `evaluate` (the measurement's
 *  key presses take longer). */
export async function webdriver({ app, env, port, tauriDriver, nativeDriver, log, scriptTimeoutMs }) {
  const args = ["--port", String(port)];
  if (nativeDriver) args.push("--native-driver", nativeDriver);
  const server = spawn(tauriDriver, args, { env, stdio: ["ignore", "pipe", "pipe"] });
  server.stdout.on("data", (d) => log(`tauri-driver: ${d}`));
  server.stderr.on("data", (d) => log(`tauri-driver: ${d}`));
  server.on("exit", (code) => log(`tauri-driver exited with ${code}`));
  const url = `http://127.0.0.1:${port}`;
  await until("tauri-driver", 30_000, async () => ((await fetch(`${url}/status`)).ok ? true : undefined));
  const request = async (method, path, body) => {
    const response = await fetch(`${url}${path}`, {
      method,
      headers: { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    const json = await response.json();
    if (!response.ok || json.value?.error) {
      throw new Error(`${method} ${path}: ${json.value?.error ?? response.status} ${json.value?.message ?? ""}`);
    }
    return json.value;
  };
  const session = await until("a WebDriver session", 120_000, () =>
    request("POST", "/session", {
      capabilities: { alwaysMatch: { "tauri:options": { application: app } } },
    }),
  );
  const base = `/session/${session.sessionId}`;
  /** The pages `killPage` stopped, ended with the app: a stopped process never ends by itself. */
  const stopped = [];
  log(`WebDriver session ${session.sessionId}`);
  if (scriptTimeoutMs) await request("POST", `${base}/timeouts`, { script: scriptTimeoutMs });
  const element = async (selector) => {
    const found = await request("POST", `${base}/element`, { using: "css selector", value: selector });
    return Object.values(found)[0];
  };
  return {
    name: "WebDriver (WebKitGTK)",
    async evaluate(expression) {
      return request("POST", `${base}/execute/async`, {
        script: `const done = arguments[arguments.length - 1];
                 Promise.resolve().then(() => (${expression})).then((v) => done({ ok: v }), (e) => done({ error: String(e && e.stack || e) }));`,
        args: [],
      }).then((value) => {
        if (value && value.error) throw new Error(value.error);
        return value?.ok;
      });
    },
    async typeInto(selector, text) {
      const id = await element(selector);
      await request("POST", `${base}/element/${id}/value`, { text });
    },
    async pressEnter(selector) {
      const id = await element(selector);
      await request("POST", `${base}/element/${id}/value`, { text: "" });
    },
    async pressKey(selector, key, { shift = false, ctrl = false } = {}) {
      const id = await element(selector);
      // A modifier is held for the keys after it until the null key lets it go.
      const held = `${ctrl ? "" : ""}${shift ? "" : ""}`;
      const text = held === "" ? KEYS[key].webdriver : `${held}${KEYS[key].webdriver}`;
      await request("POST", `${base}/element/${id}/value`, { text });
    },
    async pressCharacter(selector, character) {
      const id = await element(selector);
      await request("POST", `${base}/element/${id}/value`, { text: character });
    },
    async screenshot(file) {
      const png = await request("GET", `${base}/screenshot`);
      writeFileSync(file, Buffer.from(png, "base64"));
    },
    async viewport() {
      return false;
    },
    async windowSize() {
      const { width, height } = await request("GET", `${base}/window/rect`);
      return { width, height };
    },
    async resizeWindow(width, height) {
      await request("POST", `${base}/window/rect`, { width, height });
      return true;
    },
    async switchTo(label) {
      await until(`the window "${label}" over WebDriver`, 30_000, async () => {
        for (const handle of await request("GET", `${base}/window/handles`)) {
          await request("POST", `${base}/window`, { handle });
          const value = await request("POST", `${base}/execute/sync`, {
            script: "return window.__TAURI_INTERNALS__.metadata.currentWindow.label;",
            args: [],
          });
          if (value === label) return true;
        }
        return undefined;
      });
      log(`driving the window "${label}"`);
    },
    async evaluateIn(label, expression) {
      const current = await request("GET", `${base}/window`);
      await this.switchTo(label);
      try {
        return await this.evaluate(expression);
      } finally {
        await request("POST", `${base}/window`, { handle: current });
      }
    },
    async killPage(label) {
      const pages = pagesOf(processesOf(app));
      const last = pages.at(-1);
      if (last === undefined) throw new Error("the app has no page's process");
      if (pages.length > 1) {
        // WebKitGTK ends the automation of every window when one's page process dies.
        process.kill(last, "SIGSTOP");
        stopped.push(last);
        log(`stopped the page of the window "${label}", the last of ${pages.length} (process ${last})`);
        return;
      }
      process.kill(last, "SIGKILL");
      await until(`the end of the page of the window "${label}"`, 10_000, () => (existsSync(`/proc/${last}/exe`) ? undefined : true));
      log(`ended the page of the window "${label}", the only one (process ${last})`);
    },
    askToClose: async (title) => askToClose(title),
    alive: () => server.exitCode === null,
    // Its process, not its windows: with none left, WebDriver would say the same of an app that
    // never ends (SSH-402).
    ended: async () => processesOf(app).length === 0,
    async killApp() {
      // SIGKILL by the app's own path: nothing of it runs its exit, as in a crash.
      try {
        execFileSync("pkill", ["-KILL", "-f", app]);
      } catch {
        // None left to kill.
      }
      await sleep(1000);
    },
    // Deleting the session closes the page and not the window, so the app goes on: it is
    // WebKitWebDriver that kills it, just after it answers. tauri-driver, told to end, kills
    // WebKitWebDriver at once: too soon, and the app is left open with its window (SSH-402).
    async quit() {
      await request("DELETE", base).catch(() => {});
      await until("the app to end", 10_000, () => (processesOf(app).length === 0 ? true : undefined)).catch(() => {
        log("the app was still running 10 s after its WebDriver session: ending it");
        for (const pid of processesOf(app)) process.kill(pid, "SIGKILL");
      });
      for (const pid of stopped.splice(0)) {
        try {
          process.kill(pid, "SIGKILL");
        } catch {
          // The webview ended it.
        }
      }
      server.kill();
    },
  };
}
