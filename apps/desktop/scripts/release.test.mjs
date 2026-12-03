// The release workflow's checks (scripts/release.mjs, SSH-75) and the versions the repository
// says now, run by `npm run build` with `node --test`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import test from "node:test";
import { INSTALLER_BUDGET, checkSizes, checkVersions, cratesVersion, formatNotes } from "./release.mjs";

const root = resolve(import.meta.dirname, "../../..");

test("a tag that matches every version gives the version, and a plain one is no pre-release", () => {
  assert.deepEqual(checkVersions("v0.2.0", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }), {
    version: "0.2.0",
    prerelease: false,
  });
});

test("a version with a suffix is a pre-release", () => {
  assert.deepEqual(checkVersions("v0.2.0-rc.1", { app: "0.2.0-rc.1", page: "0.2.0-rc.1", crates: "0.2.0-rc.1" }), {
    version: "0.2.0-rc.1",
    prerelease: true,
  });
});

test("a rehearsal has no tag, and the versions must still agree", () => {
  assert.equal(checkVersions("", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }).version, "0.2.0");
  assert.throws(() => checkVersions("", { app: "0.2.0", page: "0.1.0", crates: "0.2.0" }), /package\.json 0\.1\.0/);
  assert.throws(() => checkVersions("", { app: "0.2.0", page: "0.2.0", crates: "0.1.0" }), /Cargo\.toml 0\.1\.0/);
});

test("a tag that differs from the app's version is refused, naming the tag to push", () => {
  assert.throws(() => checkVersions("v0.2.1", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }), /tag v0\.2\.0/);
  assert.throws(() => checkVersions("0.2.0", { app: "0.2.0", page: "0.2.0", crates: "0.2.0" }), /does not match/);
});

test("a version that is not X.Y.Z is refused", () => {
  assert.throws(() => checkVersions("", { app: "0.2", page: "0.2", crates: "0.2" }), /not X\.Y\.Z/);
  assert.throws(() => checkVersions("", { app: "v0.2.0", page: "v0.2.0", crates: "v0.2.0" }), /not X\.Y\.Z/);
});

test("the crates' version is read from [workspace.package], not from a dependency", () => {
  const toml = '[workspace]\nmembers = []\n\n[workspace.package]\nedition = "2024"\nversion = "1.2.3"\n\n[workspace.dependencies]\nserde = { version = "1" }\n';
  assert.equal(cratesVersion(toml), "1.2.3");
  assert.throws(() => cratesVersion('[workspace.dependencies]\nversion = "1"\n'), /no version/);
});

test("the repository's versions agree now", () => {
  const versions = {
    app: JSON.parse(readFileSync(resolve(root, "apps/desktop/src-tauri/tauri.conf.json"), "utf8")).version,
    page: JSON.parse(readFileSync(resolve(root, "apps/desktop/package.json"), "utf8")).version,
    crates: cratesVersion(readFileSync(resolve(root, "Cargo.toml"), "utf8")),
  };
  assert.doesNotThrow(() => checkVersions("", versions));
});

test("the notes are the tag's message, then every commit's subject", () => {
  const notes = formatNotes({ version: "0.2.0", message: "Routes and teams.\n", subjects: ["Add installers", "Fix a hop"] });
  assert.equal(notes, "Routes and teams.\n\n## Changes\n\n- Add installers\n- Fix a hop\n");
});

test("a lightweight tag's notes start with the version", () => {
  assert.match(formatNotes({ version: "0.2.0", message: "", subjects: ["Add installers"] }), /^SpelaionSSH 0\.2\.0\.\n/);
});

test("an installer at or over 20 MB fails PERF-2, and the AppImage is reported, not held to it", () => {
  const { table, over } = checkSizes([
    { name: "SpelaionSSH_0.2.0_x64-setup.exe", bytes: 5_000_000 },
    { name: "SpelaionSSH_0.2.0_universal.dmg", bytes: INSTALLER_BUDGET },
    { name: "SpelaionSSH_0.2.0_amd64.AppImage", bytes: 90_000_000 },
  ]);
  assert.deepEqual(over, ["SpelaionSSH_0.2.0_universal.dmg"]);
  assert.match(table, /setup\.exe \| 5\.0 MB \| met/);
  assert.match(table, /dmg \| 20\.0 MB \| \*\*over\*\*/);
  assert.match(table, /AppImage \| 90\.0 MB \| not held to it/);
});
