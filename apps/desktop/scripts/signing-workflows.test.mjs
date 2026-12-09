import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const workflow = (name) =>
  readFileSync(new URL(`../../../.github/workflows/${name}.yml`, import.meta.url), "utf8").replaceAll("\r\n", "\n");

test("the update key check can only run by hand on main in the signing environment", () => {
  const check = workflow("update-key-check");
  assert.match(check, /\non:\s*\n  workflow_dispatch:\s*\npermissions:/);
  assert.match(check, /\n    if: github\.ref == 'refs\/heads\/main'\n    environment: release-signing/);
  assert.match(check, /secrets\.RELEASE_UPDATE_KEY\b/);
});

test("release eligibility runs without secrets before a tag can enter the signing environment", () => {
  const release = workflow("release");
  const version = release.split("\n  version:\n")[1].split("\n  app:\n")[0];
  assert.doesNotMatch(version, /secrets\.|environment:/);
  const guard = version.indexOf('git merge-base --is-ancestor "$GITHUB_SHA" origin/main');
  assert.ok(guard >= 0 && guard < version.indexOf("node apps/desktop/scripts/"));
  const app = release.split("\n  app:\n")[1].split(/\n  [\w-]+:\n/)[0];
  assert.match(app, /needs: version\n    environment: \$\{\{ github.ref_type == 'tag' && 'release-signing' \|\| 'release-rehearsal' }}/);
  assert.match(app, /github.ref_type == 'tag' && secrets\.RELEASE_UPDATE_KEY\b/);
  assert.doesNotMatch(release + workflow("update-key-check"), /secrets\.TAURI_SIGNING_PRIVATE_KEY/);
});
