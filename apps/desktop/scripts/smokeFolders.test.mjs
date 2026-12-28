// The smoke test and its build leave nothing in the temporary folder (SSH-411), where several
// sessions run them at once: each run removes its own folder, by its name, and looks at no other.
import { test } from "node:test";
import assert from "node:assert/strict";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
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
