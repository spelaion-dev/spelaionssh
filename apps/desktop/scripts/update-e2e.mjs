// The end-to-end test of the app's signed updates (SSH-76): an older build updates to a newer
// one, and a tampered update, or one signed by another key, is refused.
//
//   node scripts/update-e2e.mjs          (Linux: under a display, `xvfb-run -a node …`)
//
// It makes two throwaway update keys in a temporary folder (never in the repository), builds
// the app twice with `--features update-test` (src-tauri/src/update.rs) as 0.0.1 and 0.0.2,
// signed with the first key, and serves an update manifest from 127.0.0.1. The test build
// checks and installs at start, and writes each step to `spelaionssh-update-test.jsonl` in the
// system's temporary folder; this script reads it. Then, with 0.0.1 installed:
//
//   1. the manifest offers 0.0.2 with one byte of its installer changed: refused, 0.0.1 stays;
//   2. it offers 0.0.2 signed by the other key: refused, 0.0.1 stays;
//   3. it offers 0.0.2 as built: 0.0.1 installs it and ends, 0.0.2 starts and is up to date.
//
// Windows: the NSIS installer, installed per user, as a person would. Linux: the AppImage
// (unpacked to run: a runner has no FUSE). macOS: the app bundle, built for the runner's own
// architecture. The test configuration lets the updater use plain HTTP to 127.0.0.1, which a
// release never does (`release.mjs update-config` refuses it).
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, join, resolve } from "node:path";
import { updateConfig } from "./release.mjs";

const desktop = resolve(import.meta.dirname, "..");
const root = resolve(desktop, "../..");
const target = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : join(root, "target");
const platform = process.platform;
const OLD = "0.0.1";
const NEW = "0.0.2";
const log = join(tmpdir(), "spelaionssh-update-test.jsonl");
// Its real path: macOS's temporary folder is under /var, a symbolic link, and Tauri refuses to
// update an app whose path holds one (an app in /Applications has none).
const work = realpathSync(mkdtempSync(join(tmpdir(), "spelaion-update-e2e-")));
const say = (line) => console.log(`[update-e2e] ${line}`);

function run(command, args, options = {}) {
  const result = spawnSync(command, args, { stdio: "inherit", shell: platform === "win32", ...options });
  if (result.status !== 0) throw new Error(`${command} ${args.join(" ")} ended with ${result.status}`);
}

// ── Keys and builds ──────────────────────────────────────────────────────────────────────────

function generateKey(name) {
  const file = join(work, `${name}.key`);
  // No password: `--ci` asks for none.
  run("npx", ["tauri", "signer", "generate", "-w", file, "--ci"], { cwd: desktop, env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" } });
  return file;
}

/** What each system's build makes, and the artifact the updater installs. */
const BUNDLE = {
  win32: {
    bundles: "nsis",
    artifact: (version) => join(target, "release", "bundle", "nsis", `SpelaionSSH_${version}_x64-setup.exe`),
  },
  linux: {
    bundles: "appimage",
    artifact: (version) => join(target, "release", "bundle", "appimage", `SpelaionSSH_${version}_amd64.AppImage`),
  },
  darwin: {
    bundles: "app",
    artifact: () => join(target, "release", "bundle", "macos", "SpelaionSSH.app.tar.gz"),
  },
}[platform];
if (!BUNDLE) throw new Error(`no update test for ${platform}`);

let port = 0;

function build(version, key, pubkey) {
  const committed = JSON.parse(readFileSync(join(desktop, "src-tauri", "tauri.update.conf.json"), "utf8"));
  const config = updateConfig(committed, pubkey);
  config.version = version;
  config.plugins.updater.endpoints = [`http://127.0.0.1:${port}/latest.json`];
  config.plugins.updater.dangerousInsecureTransportProtocol = true;
  const file = join(work, `update-${version}.conf.json`);
  writeFileSync(file, JSON.stringify(config));
  say(`building ${version}`);
  run("npx", ["tauri", "build", "--bundles", BUNDLE.bundles, "--features", "update-test", "--config", file, "--", "--locked"], {
    cwd: desktop,
    env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY: key, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" },
  });
  const out = join(work, version);
  mkdirSync(out);
  const artifact = BUNDLE.artifact(version);
  cpSync(artifact, join(out, basename(artifact)));
  cpSync(`${artifact}.sig`, join(out, `${basename(artifact)}.sig`));
  if (platform === "darwin") cpSync(join(target, "release", "bundle", "macos", "SpelaionSSH.app"), join(out, "SpelaionSSH.app"), { recursive: true });
  return join(out, basename(artifact));
}

// ── The update server ───────────────────────────────────────────────────────────────────────

const served = new Map();
let manifest = "{}";
const server = createServer((request, response) => {
  const name = decodeURIComponent((request.url ?? "/").slice(1));
  if (name === "latest.json") {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(manifest);
  } else if (served.has(name)) {
    const bytes = readFileSync(served.get(name));
    response.writeHead(200, { "content-type": "application/octet-stream", "content-length": bytes.length });
    response.end(bytes);
  } else {
    response.writeHead(404);
    response.end();
  }
});

function offer(name, file, signature) {
  served.set(name, file);
  const entry = { signature: signature.trim(), url: `http://127.0.0.1:${port}/${encodeURIComponent(name)}` };
  const keys = ["windows-x86_64", "windows-x86_64-nsis", "linux-x86_64", "linux-x86_64-appimage", "darwin-aarch64", "darwin-x86_64", "darwin-aarch64-app", "darwin-x86_64-app"];
  manifest = JSON.stringify({ version: NEW, notes: "update-e2e", pub_date: new Date().toISOString(), platforms: Object.fromEntries(keys.map((key) => [key, entry])) });
}

// ── The installed app ───────────────────────────────────────────────────────────────────────

const personal = join(work, "personal");
mkdirSync(personal);
const appImage = join(work, "app", "SpelaionSSH.AppImage");
const macApp = join(work, "Applications", "SpelaionSSH.app");
const windowsDir = join(process.env.LOCALAPPDATA ?? "", "SpelaionSSH");

function install(oldArtifact) {
  if (platform === "win32") {
    run(oldArtifact, ["/S"], { shell: false });
  } else if (platform === "linux") {
    mkdirSync(join(work, "app"));
    cpSync(oldArtifact, appImage);
    execFileSync("chmod", ["+x", appImage]);
  } else {
    mkdirSync(join(work, "Applications"));
    cpSync(join(work, OLD, "SpelaionSSH.app"), macApp, { recursive: true });
  }
}

function installedApp() {
  if (platform === "win32") return join(windowsDir, "spelaionssh-desktop.exe");
  if (platform === "linux") return appImage;
  return join(macApp, "Contents", "MacOS", "spelaionssh-desktop");
}

function readLog() {
  if (!existsSync(log)) return [];
  return readFileSync(log, "utf8")
    .split(/\r?\n/)
    .filter((line) => line.trim() !== "")
    .map((line) => JSON.parse(line));
}

/** Starts the installed app and waits until the log shows `done`, or fails after `seconds`. */
async function start(done, seconds) {
  rmSync(log, { force: true });
  const env = { ...process.env, SPELAION_USER_DIR: personal, APPIMAGE_EXTRACT_AND_RUN: "1" };
  if (platform === "win32") env.WEBVIEW2_USER_DATA_FOLDER = join(work, "webview2");
  const child = spawn(installedApp(), [], { env, stdio: "inherit", detached: platform !== "win32" });
  const deadline = Date.now() + seconds * 1000;
  while (Date.now() < deadline) {
    const lines = readLog();
    if (done(lines)) {
      // Give the last process time to end by itself (`app.exit` after its line).
      await new Promise((resolveWait) => setTimeout(resolveWait, 3000));
      return lines;
    }
    await new Promise((resolveWait) => setTimeout(resolveWait, 1000));
  }
  try {
    child.kill();
  } catch {
    // It had ended.
  }
  throw new Error(`timed out; the log says: ${JSON.stringify(readLog())}`);
}

const refusedAt = (version) => (lines) =>
  lines.some((line) => line.event === "error" && line.version === version && line.error?.kind === "updateRefused");
const failure = (lines) => lines.find((line) => line.event === "error" || line.event === "notConfigured");

function sha256(file) {
  return createHash("sha256").update(readFileSync(file)).digest("hex");
}

// ── The test ────────────────────────────────────────────────────────────────────────────────

const results = [];
try {
  await new Promise((resolveListen) => server.listen(0, "127.0.0.1", resolveListen));
  port = server.address().port;
  say(`work folder ${work}, update server on port ${port}`);

  const keyA = generateKey("a");
  const keyB = generateKey("b");
  const pubA = readFileSync(`${keyA}.pub`, "utf8");
  const oldArtifact = build(OLD, keyA, pubA);
  const newArtifact = build(NEW, keyA, pubA);
  const newName = basename(newArtifact);
  const goodSignature = readFileSync(`${newArtifact}.sig`, "utf8");

  // One byte changed in the middle, the signature left as it was.
  const tampered = join(work, "tampered", newName);
  mkdirSync(join(work, "tampered"));
  const bytes = readFileSync(newArtifact);
  bytes[Math.floor(bytes.length / 2)] ^= 0xff;
  writeFileSync(tampered, bytes);

  // The same installer, signed by a key the app does not know, for the same version.
  const otherKey = join(work, "other-key", newName);
  mkdirSync(join(work, "other-key"));
  cpSync(newArtifact, otherKey);
  run("npx", ["tauri", "signer", "sign", "-f", keyB, "--app-version", NEW, otherKey], {
    cwd: desktop,
    env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: "" },
  });
  const otherSignature = readFileSync(`${otherKey}.sig`, "utf8");

  install(oldArtifact);
  const installedBefore = sha256(installedApp());

  say("1. a tampered update");
  offer(`tampered-${newName}`, tampered, goodSignature);
  let lines = await start((all) => refusedAt(OLD)(all) || failure(all) !== undefined, 180);
  if (!refusedAt(OLD)(lines)) throw new Error(`the tampered update was not refused: ${JSON.stringify(lines)}`);
  if (sha256(installedApp()) !== installedBefore) throw new Error("the tampered update changed the installed app");
  results.push("a tampered update is refused, and the installed app is unchanged");

  say("2. an update signed by another key");
  offer(`other-key-${newName}`, otherKey, otherSignature);
  lines = await start((all) => refusedAt(OLD)(all) || failure(all) !== undefined, 180);
  if (!refusedAt(OLD)(lines)) throw new Error(`the update signed by another key was not refused: ${JSON.stringify(lines)}`);
  if (sha256(installedApp()) !== installedBefore) throw new Error("the wrongly signed update changed the installed app");
  results.push("an update signed by another key is refused, and the installed app is unchanged");

  say("3. the update as built");
  offer(newName, newArtifact, goodSignature);
  lines = await start(
    (all) => all.some((line) => line.event === "upToDate" && line.version === NEW) || failure(all) !== undefined,
    300,
  );
  if (!lines.some((line) => line.event === "available" && line.version === OLD && line.update === NEW)) {
    throw new Error(`0.0.1 did not find 0.0.2: ${JSON.stringify(lines)}`);
  }
  if (!lines.some((line) => line.event === "upToDate" && line.version === NEW)) {
    throw new Error(`0.0.2 did not start after the update: ${JSON.stringify(lines)}`);
  }
  if (sha256(installedApp()) === installedBefore) throw new Error("the installed app did not change");
  results.push("0.0.1 installs 0.0.2, which starts by itself and finds itself up to date");
} finally {
  server.close();
  if (platform === "win32" && existsSync(join(windowsDir, "uninstall.exe"))) {
    spawnSync(join(windowsDir, "uninstall.exe"), ["/S"], { stdio: "inherit" });
  }
  for (const line of results) say(`passed: ${line}`);
}
say("all passed");
// The keys and builds were throwaway: nothing of them is kept.
rmSync(work, { recursive: true, force: true });
