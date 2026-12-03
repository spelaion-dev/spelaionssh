// The release workflow's checks (scripts/release.mjs, SSH-75) and the versions the repository
// says now, run by `npm run build` with `node --test`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import test from "node:test";
import { INSTALLER_BUDGET, buildManifest, checkSizes, checkVersions, cratesVersion, formatNotes, signedVersion, updateConfig } from "./release.mjs";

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

// ── Signed updates (SSH-76) ────────────────────────────────────────────────────────────────

const committed = JSON.parse(readFileSync(resolve(root, "apps/desktop/src-tauri/tauri.update.conf.json"), "utf8"));

/** A Tauri update signature's shape: minisign's two comments, made for `version`. */
function signature(version) {
  const lines = ["untrusted comment: signature from tauri secret key", "RUQ9", `trusted comment: timestamp:1796288305 file:x version:${version}`, "P4vs", ""];
  return Buffer.from(lines.join(String.fromCharCode(10))).toString("base64");
}

test("the committed update configuration verifies signed versions from the project's releases only", () => {
  const updater = committed.plugins.updater;
  assert.equal(updater.requireSignedVersion, true);
  assert.equal(committed.bundle.createUpdaterArtifacts, true);
  assert.ok(updater.endpoints.every((url) => url.startsWith("https://github.com/spelaion-dev/spelaionssh/releases/")));
  assert.ok(!("dangerousInsecureTransportProtocol" in updater));
});

test("a build without the public key is refused, saying where the key goes", () => {
  const empty = structuredClone(committed);
  empty.plugins.updater.pubkey = "";
  assert.throws(() => updateConfig(empty, null), /no public key.*docs\/releasing\.md/);
  assert.equal(updateConfig(empty, " dGhyb3dhd2F5 ").plugins.updater.pubkey, "dGhyb3dhd2F5");
});

test("an update configuration that weakens verification or looks elsewhere is refused", () => {
  const keyed = structuredClone(committed);
  keyed.plugins.updater.pubkey = "a2V5";
  assert.doesNotThrow(() => updateConfig(keyed, null));
  const unsigned = structuredClone(keyed);
  unsigned.plugins.updater.requireSignedVersion = false;
  assert.throws(() => updateConfig(unsigned, null), /requireSignedVersion/);
  const insecure = structuredClone(keyed);
  insecure.plugins.updater.dangerousInsecureTransportProtocol = true;
  assert.throws(() => updateConfig(insecure, null), /dangerous/);
  const elsewhere = structuredClone(keyed);
  elsewhere.plugins.updater.endpoints = ["https://example.com/latest.json"];
  assert.throws(() => updateConfig(elsewhere, null), /endpoint/);
});

test("the version a signature was made for is read from its trusted comment", () => {
  assert.equal(signedVersion(signature("0.2.0")), "0.2.0");
  const unversioned = ["untrusted comment: x", "RUQ", "trusted comment: timestamp:1 file:x", "AA", ""].join(String.fromCharCode(10));
  assert.equal(signedVersion(Buffer.from(unversioned).toString("base64")), null);
});

const artifacts = (version) => [
  { name: "SpelaionSSH_0.2.0_x64-setup.exe", signature: signature(version) },
  { name: "SpelaionSSH_0.2.0_universal.app.tar.gz", signature: signature(version) },
  { name: "SpelaionSSH_0.2.0_amd64.AppImage", signature: signature(version) },
  { name: "spelaionssh_0.2.0_amd64.deb", signature: signature(version) },
  { name: "SpelaionSSH-0.2.0-1.x86_64.rpm", signature: null },
  { name: "SpelaionSSH_0.2.0_universal.dmg", signature: null },
];

test("the manifest names every platform's signed artifact on the tag's release", () => {
  const { manifest, skipped } = buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "Notes", date: "2026-12-03T00:00:00Z", files: artifacts("0.2.0") });
  assert.equal(manifest.version, "0.2.0");
  assert.deepEqual(Object.keys(manifest.platforms).sort(), [
    "darwin-aarch64", "darwin-aarch64-app", "darwin-x86_64", "darwin-x86_64-app",
    "linux-x86_64", "linux-x86_64-appimage", "linux-x86_64-deb", "windows-x86_64", "windows-x86_64-nsis",
  ]);
  assert.equal(manifest.platforms["windows-x86_64"].url, "https://github.com/spelaion-dev/spelaionssh/releases/download/v0.2.0/SpelaionSSH_0.2.0_x64-setup.exe");
  assert.equal(manifest.platforms["darwin-aarch64"].url, manifest.platforms["darwin-x86_64"].url);
  assert.deepEqual(skipped, ["SpelaionSSH-0.2.0-1.x86_64.rpm"]);
});

test("a manifest with a required artifact unsigned, or signed for another version, is refused", () => {
  const unsigned = artifacts("0.2.0").map((file) => (file.name.endsWith(".AppImage") ? { ...file, signature: null } : file));
  assert.throws(() => buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "", date: "", files: unsigned }), /linux-x86_64.*no \.sig/);
  const missing = artifacts("0.2.0").filter((file) => !file.name.endsWith("-setup.exe"));
  assert.throws(() => buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "", date: "", files: missing }), /windows-x86_64/);
  assert.throws(() => buildManifest({ tag: "v0.2.0", version: "0.2.0", notes: "", date: "", files: artifacts("0.1.0") }), /signed for version 0\.1\.0/);
});
