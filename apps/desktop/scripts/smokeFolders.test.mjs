// The smoke test and its build leave nothing in the temporary folder (SSH-411), where several
// sessions run them at once: each run removes its own folder, by its name, and looks at no other.
// Nor do the guide's pictures and the measurements (SSH-415).
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { spawn } from "node:child_process";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "../smoke/folders.mjs";

const smoke = (name) => readFileSync(join(import.meta.dirname, "..", "smoke", name), "utf8");

/** A folder, and a program that works inside it for `ms`: Windows removes no such folder, as it
 *  removes no profile that WebView2's processes still have open. */
async function heldFolder(t, ms) {
  const folder = mkdtempSync(join(tmpdir(), "spelaion-held-"));
  const inside = join(folder, "data", "webview", "profile");
  mkdirSync(inside, { recursive: true });
  writeFileSync(join(folder, "settings.toml"), "");
  const holder = spawn(process.execPath, ["-e", `console.log("here"); setTimeout(() => {}, ${ms})`], {
    cwd: inside,
    windowsHide: true,
    stdio: ["ignore", "pipe", "inherit"],
  });
  const gone = new Promise((done) => holder.once("exit", done));
  t.after(async () => {
    holder.kill();
    await gone;
    await removeFolder(folder, () => {});
  });
  await new Promise((here) => holder.stdout.once("data", here));
  return folder;
}

test("a run's folder is removed once the webview lets go of it", async (t) => {
  const folder = await heldFolder(t, 1_500);
  const said = [];
  await removeFolder(folder, (line) => said.push(line));
  assert.deepEqual(said, []);
  assert.equal(existsSync(folder), false);
});

test("a folder still held at the end of the wait is left, and the log names it", { skip: process.platform !== "win32" && "only Windows keeps a folder in use" }, async (t) => {
  const folder = await heldFolder(t, 60_000);
  // With a folder inside held too, the wait is still the one asked for.
  const said = [];
  const started = Date.now();
  await removeFolder(folder, (line) => said.push(line), 500);
  assert.ok(Date.now() - started < 5_000, `it took ${Date.now() - started} ms`);
  assert.equal(said.length, 1);
  assert.ok(said[0].startsWith(`left ${folder}: `), said[0]);
  assert.equal(existsSync(folder), true);
});

test("the smoke test has one folder in the temporary folder, and its build none", () => {
  const made = (text) => text.match(/\btmpdir\(\)/g)?.length ?? 0;
  assert.equal(made(smoke("run.mjs")), 1);
  assert.equal(made(smoke("build.mjs")), 0);
});

/** Runs `script` with `args` and a temporary folder of its own, until it ends, and says what it left
 *  there and how it ended. No program it starts opens a console. */
async function leftBy(t, script, args, env) {
  const top = mkdtempSync(join(tmpdir(), "spelaion-left-"));
  t.after(() => removeFolder(top, () => {}));
  const temporary = join(top, "tmp");
  mkdirSync(temporary);
  const child = spawn(process.execPath, [join(import.meta.dirname, "..", script), ...args], {
    env: { ...process.env, TEMP: temporary, TMP: temporary, TMPDIR: temporary, ...env(top) },
    windowsHide: true,
    stdio: ["ignore", "pipe", "pipe"],
  });
  let said = "";
  for (const stream of [child.stdout, child.stderr]) stream.on("data", (text) => (said += text));
  const code = await new Promise((done) => child.once("close", done));
  return { left: readdirSync(temporary), code, said };
}

test("a measured start of an app that ends too soon leaves nothing, though its webview goes on a while", async (t) => {
  // The app is Node, which ends at once, and leaves a program at work in the webview's folder as
  // WebView2's processes are left.
  const { left, code, said } = await leftBy(t, "scripts/budgets.mjs", ["launch", process.execPath, "never-written.json", "--show-window"], (top) => {
    const app = join(top, "app.cjs");
    writeFileSync(
      app,
      `const folder = process.env.WEBVIEW2_USER_DATA_FOLDER;
       if (folder) {
         require("node:fs").mkdirSync(folder, { recursive: true });
         const { WEBVIEW2_USER_DATA_FOLDER, ...env } = process.env;
         require("node:child_process").spawn(process.execPath, ["-e", "setTimeout(() => {}, 1500)"], { cwd: folder, env, detached: true, windowsHide: true, stdio: "ignore" }).unref();
         process.exit(3);
       }`,
    );
    return { NODE_OPTIONS: `--require "${app.replaceAll("\\", "/")}"` };
  });
  assert.equal(code, 1, said);
  assert.match(said, /The app ended with 3 before a window was usable/);
  assert.deepEqual(left, []);
});

test("the guide's pictures leave nothing when they fail before the app starts", async (t) => {
  // The test servers' keys are not there.
  const { left, code, said } = await leftBy(t, "smoke/guide-shots.mjs", ["light"], (top) => {
    const program = join(top, "program");
    writeFileSync(program, "");
    return { SMOKE_APP: program, SMOKE_CLI: program, SMOKE_KEYS: join(top, "no-keys"), SHOTS_HOME: join(top, "home"), SHOTS_OUT: join(top, "out") };
  });
  assert.equal(code, 1, said);
  assert.match(said, /ENOENT.*no-keys/);
  assert.deepEqual(left, []);
});

test("whatever gives the webview a folder in the temporary folder removes it with `removeFolder`", () => {
  const desktop = join(import.meta.dirname, "..");
  const scripts = ["scripts", "smoke"].flatMap((folder) =>
    readdirSync(join(desktop, folder))
      .filter((name) => name.endsWith(".mjs") && !name.endsWith(".test.mjs"))
      .map((name) => ({ name: `${folder}/${name}`, text: readFileSync(join(desktop, folder, name), "utf8") }))
      .filter(({ text }) => /\bmkdtempSync\(/.test(text) && /\bWEBVIEW2_USER_DATA_FOLDER\b/.test(text)),
  );
  assert.deepEqual(scripts.map(({ name }) => name).sort(), ["scripts/budgets.mjs", "scripts/measure.mjs", "smoke/guide-shots.mjs", "smoke/run.mjs"]);
  for (const { name, text } of scripts) {
    assert.ok(/\bawait removeFolder\(/.test(text), `${name} does not call it`);
    assert.ok(!/\bmaxRetries\b/.test(text), `${name}: Node's own tries do not wait on Windows`);
  }
});
