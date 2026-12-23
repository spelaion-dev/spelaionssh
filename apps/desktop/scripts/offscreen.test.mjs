// Tests never take the focus or show a window on the computer they run on (SSH-326): what
// smoke/offscreen.mjs gives the app, and that everything that starts it for a test asks there.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { appEnv, isOffScreen, measurementRefusal, refusal, showsWindow } from "../smoke/offscreen.mjs";

const desktop = join(import.meta.dirname, "..");
const read = (...path) => readFileSync(join(desktop, ...path), "utf8");

test("on Windows the app's windows stay off the screen unless the run is watched", () => {
  assert.equal(isOffScreen(appEnv({ PATH: "p" }, "win32")), true);
  assert.equal(appEnv({ PATH: "p" }, "win32").PATH, "p");
  assert.equal(showsWindow({ SMOKE_SHOW_WINDOW: "1" }), true);
  // Watching wins over a variable left in the shell.
  assert.equal(isOffScreen(appEnv({ SMOKE_SHOW_WINDOW: "1", SPELAION_E2E_OFFSCREEN: "1" }, "win32")), false);
  // Only "1" shows them.
  assert.equal(isOffScreen(appEnv({ SMOKE_SHOW_WINDOW: "0" }, "win32")), true);
});

test("on Linux the app opens on xvfb-run's display, never on a Wayland desktop's", () => {
  const env = appEnv({ DISPLAY: ":99", WAYLAND_DISPLAY: "wayland-0" }, "linux");
  assert.deepEqual(env, { DISPLAY: ":99", GDK_BACKEND: "x11" });
  assert.equal(appEnv({ WAYLAND_DISPLAY: "wayland-0", SMOKE_SHOW_WINDOW: "1" }, "linux").WAYLAND_DISPLAY, "wayland-0");
});

test("on Linux a run on the person's own display is refused, saying how", () => {
  assert.match(refusal({ DISPLAY: ":0" }, "linux"), /xvfb-run.*SMOKE_SHOW_WINDOW=1/s);
  assert.equal(refusal({ DISPLAY: ":99", XAUTHORITY: "/tmp/xvfb-run.Ab12Cd/Xauthority" }, "linux"), null);
  assert.equal(refusal({ DISPLAY: ":0", SMOKE_SHOW_WINDOW: "1" }, "linux"), null);
  assert.equal(refusal({}, "win32"), null);
});

test("a measurement that needs the screen starts on Windows only when asked by its own switch", () => {
  assert.match(measurementRefusal("it presses real keys", "--take-focus", false, "win32"), /--take-focus/);
  assert.equal(measurementRefusal("it presses real keys", "--take-focus", true, "win32"), null);
  assert.equal(measurementRefusal("it presses real keys", "--take-focus", false, "linux"), null);
});

test("every script that starts the app gives it this module's environment, or refuses", () => {
  const starts = [];
  for (const folder of ["smoke", "scripts"]) {
    for (const name of readdirSync(join(desktop, folder))) {
      if (!name.endsWith(".mjs") || name.endsWith(".test.mjs") || name === "drivers.mjs") continue;
      const text = read(folder, name);
      if (/\b(cdp|webdriver)\(\{|spawn\(binary/.test(text)) starts.push([name, text]);
    }
  }
  assert.deepEqual(starts.map(([name]) => name).sort(), ["budgets.mjs", "guide-shots.mjs", "measure.mjs", "run.mjs"]);
  for (const [name, text] of starts) {
    assert.match(text, /appEnv\(|measurementRefusal\(/, `${name} starts the app without asking smoke/offscreen.mjs`);
  }
});

// Refused before anything is built, written or started, so these run on the person's computer.
for (const [name, args, flag] of [
  ["measure.mjs", [], "--take-focus"],
  ["budgets.mjs", ["launch", "no-such-app.exe", "no-such-out.json"], "--show-window"],
]) {
  test(`${name} refuses on Windows without ${flag}`, { skip: process.platform !== "win32" }, () => {
    const run = spawnSync(process.execPath, [join(desktop, "scripts", name), ...args], { encoding: "utf8", windowsHide: true, timeout: 30_000 });
    assert.equal(run.status, 1);
    assert.match(run.stderr, new RegExp(flag));
  });
}

test("the smoke build keeps drawing a window that is off the screen", () => {
  const build = read("smoke", "build.mjs");
  for (const flag of ["CalculateNativeWinOcclusion", "--disable-backgrounding-occluded-windows", "--disable-renderer-backgrounding", "--disable-background-timer-throttling"]) {
    assert.ok(build.includes(flag), flag);
  }
});
