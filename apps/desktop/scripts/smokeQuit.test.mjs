// How the smoke test ends the app over WebDriver (SSH-402): smoke/drivers.mjs lets the driver end
// before the app only once the app has ended, and says that it has by its process. The driver here
// is a stand-in that ends the app as WebKitWebDriver does: a moment after it answers.
import { test } from "node:test";
import assert from "node:assert/strict";
import { copyFileSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { processesOf, webdriver } from "../smoke/drivers.mjs";

/** Answers what `webdriver` asks. Its app has no window, and is killed `KILL_AFTER_MS` after the
 *  session is deleted, unless the driver is ended first: then nothing ends it. */
const DRIVER = `#!${process.execPath}
const { spawn } = require("node:child_process");
let app;
require("node:http").createServer((request, response) => {
  let body = "";
  request.on("data", (chunk) => (body += chunk)).on("end", () => {
    const answer = (value) => response.end(JSON.stringify({ value }));
    if (request.method === "POST" && request.url === "/session") {
      const program = JSON.parse(body).capabilities.alwaysMatch["tauri:options"].application;
      // It ends on its own after half a minute, whatever becomes of the test.
      app = spawn(program, ["-c", "i=0; while [ $i -lt 150 ]; do sleep 0.2; i=$((i + 1)); done"], { detached: true, stdio: "ignore" });
      app.on("spawn", () => answer({ sessionId: "1" }));
    } else if (request.method === "DELETE") {
      setTimeout(() => app.kill("SIGKILL"), Number(process.env.KILL_AFTER_MS));
      answer(null);
    } else answer([]);
  });
}).listen(Number(process.argv[process.argv.indexOf("--port") + 1]), "127.0.0.1");
`;

/** A port nothing listens on. */
function freePort() {
  return new Promise((resolve, reject) => {
    const server = createServer().on("error", reject);
    server.listen(0, "127.0.0.1", () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

/** Runs `check` with the app's path and the driver driving it, and leaves neither running. */
async function driving(killAfterMs, check) {
  const folder = mkdtempSync(join(tmpdir(), "spelaion-smoke-quit-"));
  const app = join(folder, "app");
  const tauriDriver = join(folder, "tauri-driver");
  copyFileSync("/bin/sh", app);
  writeFileSync(tauriDriver, DRIVER, { mode: 0o755 });
  let driver;
  try {
    const env = { ...process.env, KILL_AFTER_MS: String(killAfterMs) };
    driver = await webdriver({ app, env, port: await freePort(), tauriDriver, log: () => {} });
    // Not how many: the shell is two for an instant, each time it starts its `sleep`.
    assert.notEqual(processesOf(app).length, 0);
    await check(driver, app);
  } finally {
    await driver?.quit();
    for (const pid of processesOf(app)) process.kill(pid, "SIGKILL");
    rmSync(folder, { recursive: true, force: true });
  }
}

const skip = process.platform === "linux" ? false : "the app is driven over WebDriver on Linux only";

test("the driver is not ended before it has ended the app", { skip }, () =>
  driving(700, async (driver, app) => {
    await driver.quit();
    assert.deepEqual(processesOf(app), [], "the app was left open");
  }));

test("an app with no window left has not ended while its process goes on", { skip }, () =>
  driving(0, async (driver) => {
    assert.equal(await driver.ended(), false);
    await driver.quit();
    assert.equal(await driver.ended(), true);
  }));
