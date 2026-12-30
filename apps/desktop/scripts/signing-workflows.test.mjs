// What the release workflows may do and with which secrets (.github/workflows/release*.yml and
// update-key-check.yml), what may leave a cache where they run (caches.yml), and which commits
// .github/scripts/release-source.sh lets be released.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const workflow = (name) =>
  readFileSync(new URL(`../../../.github/workflows/${name}.yml`, import.meta.url), "utf8").replaceAll("\r\n", "\n");

function job(workflow, name) {
  const body = workflow.split(`\n  ${name}:\n`)[1];
  assert.ok(body, `Missing ${name} job`);
  return body.split(/\n  [\w-]+:\n/)[0];
}

/** What a workflow says before its jobs, and each of its jobs, without the comments. */
function jobs(name) {
  const [head, body] = workflow(name).replaceAll(/^ *#.*\n/gm, "").split("\njobs:\n");
  return { head: `${head}\n`, jobs: new Map(body.split(/^  (?=[\w-]+:\n)/m).filter(Boolean).map((text) => [text.match(/^[\w-]+/)[0], text])) };
}
const WORKFLOWS = readdirSync(new URL("../../../.github/workflows/", import.meta.url)).map((file) => file.replace(/\.ya?ml$/, ""));

test("the update key check can only run by hand on main in the signing environment", () => {
  const check = workflow("update-key-check");
  assert.match(check, /\non:\s*\n  workflow_dispatch:\s*\npermissions:/);
  assert.match(check, /\n    if: github\.ref == 'refs\/heads\/main'\n    environment: release-signing/);
  assert.match(check, /secrets\.RELEASE_UPDATE_KEY\b/);
});

test("a release reads no cache, and neither does the check of its key", () => {
  // GitHub enforces it: what runs in them is given no way to read one, whatever its steps ask for.
  for (const name of ["release", "update-key-check"]) {
    const { head, jobs: all } = jobs(name);
    assert.match(head, /^cache-mode: none$/m, name);
    assert.ok(all.size > 0);
    for (const [job, body] of all) {
      assert.doesNotMatch(body, /cache-mode:/, `${name}, ${job}`);
      assert.doesNotMatch(body, /rust-cache@|actions\/cache|^ +cache: |build-caches/m, `${name}, ${job}`);
      // Another workflow would have a mode of its own.
      assert.doesNotMatch(body, /^    uses: /m, `${name}, ${job}`);
    }
  }
});

test("only what is in dev leaves a cache in main", () => {
  assert.ok(WORKFLOWS.includes("caches") && WORKFLOWS.includes("ci"));
  // With these, a pull request or a comment of anybody would run in the name of `main`.
  for (const name of WORKFLOWS) assert.doesNotMatch(jobs(name).head, /\b(?:pull_request_target|workflow_run|issue_comment|pull_request_review\w*|discussion\w*|issues)\b/, name);

  const { head, jobs: all } = jobs("caches");
  const triggers = head.split("\non:\n")[1].split(/^\w/m)[0];
  assert.deepEqual([...triggers.matchAll(/^  (\w+):/gm)].map(([, event]) => event), ["schedule", "workflow_dispatch", "pull_request"]);
  // By hand, it takes nothing.
  assert.match(triggers, /^  workflow_dispatch:\n  \w/m);
  assert.match(head, /\npermissions:\n  contents: read\n\n/);
  assert.doesNotMatch(head, /cache-mode:/);
  assert.deepEqual([...all.keys()], ["build"]);
  const build = all.get("build");
  assert.doesNotMatch(build, /permissions:|secrets|environment:|cache-mode:/);
  assert.match(build, /^    if: github\.ref == 'refs\/heads\/main' \|\| github\.event_name == 'pull_request'$/m);
  // Its two steps: `dev`, and what it says to build. A pull request builds itself, and saves nothing.
  assert.equal(build.split("\n      - ").length, 3);
  assert.match(build, /^          ref: \$\{\{ github\.event_name != 'pull_request' && 'dev' \|\| '' \}\}$/m);
  assert.match(build, /^          persist-credentials: false$/m);
  assert.match(build, /^          rehearsal: \$\{\{ github\.event_name == 'pull_request' \}\}$/m);
  const action = readFileSync(new URL("../../../.github/actions/build-caches/action.yml", import.meta.url), "utf8").replaceAll("\r\n", "\n");
  // Built from nothing each time: what is in a cache does not go on to the next.
  assert.match(action, /^        lookup-only: true$/m);
  assert.deepEqual([...action.matchAll(/^        save(?:-if)?: (.+)$/gm)].map(([, when]) => when), ["${{ inputs.rehearsal != 'true' }}"]);
  // The only thing in it that can save or read one.
  assert.equal(action.match(/uses: \S*cache\S*/g).length, 1);
  assert.doesNotMatch(action, /^ +cache: |secrets|github\.token/m);
  // Pinned to a commit, as everything that leaves something in `main`.
  for (const [, at] of `${workflow("caches")}${action}`.matchAll(/uses: [\w./-]+@(\S+)/g)) assert.match(at, /^[0-9a-f]{40}$/);
});

test("the tag workflow only dispatches the main workflow with the pushed tag and SHA", () => {
  const dispatcher = workflow("release-tag");
  assert.match(dispatcher, /\non:\n  push:\n    tags: \["v\*"\]/);
  assert.match(dispatcher, /^    if: github\.ref_type == 'tag' && !github\.event\.deleted$/m);
  assert.match(dispatcher, /\bactions: write\b/);
  assert.doesNotMatch(dispatcher, /environment:|contents: write|actions\/checkout/);
  assert.match(dispatcher, /gh workflow run release\.yml .*--ref main\b/);
  assert.match(dispatcher, /"release_tag=\$GITHUB_REF_NAME"/);
  assert.match(dispatcher, /"release_sha=\$RELEASE_SHA"/);
  assert.match(dispatcher, /RELEASE_SHA: \$\{\{ github\.event\.after \}\}/);
  for (const [, secret] of dispatcher.matchAll(/\bsecrets\.([A-Z_]+)/g)) {
    assert.equal(secret, "GITHUB_TOKEN");
  }
});

test("release eligibility runs without signing secrets before source code from the tag runs", () => {
  const release = workflow("release");
  const triggers = release.split("\non:\n")[1].split(/^\w/m)[0];
  assert.doesNotMatch(triggers, /^  push:/m);
  assert.match(triggers, /^  pull_request:/m);
  assert.match(triggers, /^      - \.github\/workflows\/release-tag\.yml$/m);
  assert.match(triggers, /^      - \.github\/scripts\/release-source\.sh$/m);
  assert.match(triggers, /^  workflow_dispatch:/m);
  assert.match(triggers, /^      release_tag:/m);
  assert.match(triggers, /^      release_sha:/m);

  const version = job(release, "version");
  assert.doesNotMatch(version, /secrets\.|environment:|contents: write/);
  const validate = version.indexOf(".github/scripts/release-source.sh");
  const checkout = version.indexOf("git checkout --detach");
  const versionScript = version.indexOf("node apps/desktop/scripts/");
  assert.ok(validate >= 0 && validate < checkout && checkout < versionScript);
  assert.match(version, /RELEASE_TAG: \$\{\{ inputs\.release_tag \}\}/);
  assert.match(version, /RELEASE_SHA: \$\{\{ inputs\.release_sha \}\}/);
  assert.doesNotMatch(version.slice(0, version.indexOf("RELEASE_TAG:")), /\binputs\./);
  assert.match(version, /REVISION: \$\{\{ steps\.source\.outputs\.sha \}\}\n +run: git checkout --detach "\$REVISION"/);
  assert.match(version, /^      sha: \$\{\{ steps\.source\.outputs\.sha \}\}$/m);
  assert.match(version, /^      tag: \$\{\{ steps\.source\.outputs\.tag \}\}$/m);

  for (const name of ["app", "measure", "manifest", "budgets"]) {
    assert.match(job(release, name), /^          ref: \$\{\{ needs\.version\.outputs\.sha \}\}$/m, name);
  }
});

test("only verified releases on main reach the signing environment and publish", () => {
  const release = workflow("release");
  const app = job(release, "app");
  assert.match(app, /^    needs: version$/m);
  const production = "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && needs.version.outputs.tag != ''";
  assert.equal(app.match(/^    environment: (.+)$/m)?.[1],
    "${{ " + production + " && 'release-signing' || 'release-rehearsal' }}");
  assert.equal(app.match(/^      PRODUCTION: (.+)$/m)?.[1], "${{ " + production + " }}");
  assert.match(app, /env\.PRODUCTION == 'true' && secrets\.RELEASE_UPDATE_KEY \|\| ''/);
  assert.match(app, /env\.PRODUCTION == 'true' && secrets\.RELEASE_UPDATE_KEY_PASSWORD \|\| ''/);
  assert.doesNotMatch(release.replace(app, ""), /secrets\.RELEASE_UPDATE_KEY(?:_PASSWORD)?\b|environment:.*release-signing/);
  assert.doesNotMatch(release + workflow("update-key-check"), /secrets\.TAURI_SIGNING_PRIVATE_KEY/);

  const publish = job(release, "release");
  assert.equal(publish.match(/^    if: (.+)$/m)?.[1], production);
  assert.doesNotMatch(release.replace(publish, ""), /^\s*contents: write$/m);
  assert.match(publish, /RELEASE_TAG: \$\{\{ needs\.version\.outputs\.tag \}\}/);
  assert.match(publish, /EXPECTED_TAG_OBJECT: \$\{\{ needs\.version\.outputs\.tag_object \}\}/);
  assert.doesNotMatch(publish, /GITHUB_REF_NAME/);
  const checkTag = publish.indexOf('gh api "repos/$GH_REPO/git/ref/tags/$RELEASE_TAG"');
  const rejectMovedTag = publish.indexOf('if [ "$current" != "$EXPECTED_TAG_OBJECT" ]; then');
  const releaseCommand = publish.indexOf("gh release");
  assert.ok(checkTag >= 0 && checkTag < rejectMovedTag && rejectMovedTag < releaseCommand);
  assert.match(publish.slice(rejectMovedTag, releaseCommand), /\bexit 1\b/);
});

test("the release validator binds the requested tag to an exact commit on the dispatch revision", (t) => {
  const repo = mkdtempSync(join(tmpdir(), "spelaionssh-release-"));
  t.after(() => rmSync(repo, { recursive: true, force: true }));
  const env = {
    ...process.env,
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_CONFIG_GLOBAL: join(repo, "gitconfig"),
  };
  const git = (...args) => execFileSync("git", args, { cwd: repo, env, encoding: "utf8" }).trim();
  git("init", "--quiet", "--initial-branch=main");
  git("config", "user.name", "Release workflow test");
  git("config", "user.email", "test@example.invalid");
  const commit = (subject) => {
    git("commit", "--quiet", "--allow-empty", "-m", subject);
    return git("rev-parse", "HEAD");
  };
  const tagged = commit("Release commit");
  git("tag", "-a", "v1.2.3", "-m", "Release notes");
  const tagObject = git("rev-parse", "refs/tags/v1.2.3");
  git("tag", "v1.2.4-rc.1");
  const dispatch = commit("Main at workflow dispatch");
  git("switch", "--quiet", "--create", "off-main");
  const offMain = commit("Outside main");
  git("tag", "v1.2.5");
  git("switch", "--quiet", "main");
  const later = commit("Main advanced after workflow dispatch");
  git("tag", "v1.2.6");

  // Use Git for Windows' Bash even if a WSL launcher appears first on PATH.
  const bash = process.platform === "win32" ? resolve(git("--exec-path"), "../../../bin/bash.exe") : "bash";
  const script = fileURLToPath(new URL("../../../.github/scripts/release-source.sh", import.meta.url));
  const output = join(repo, "outputs");
  function run(description, options, expected) {
    const { event = "workflow_dispatch", ref = "refs/heads/main", sha = dispatch, tag = "", inputSha = "" } = options;
    writeFileSync(output, "");
    const result = spawnSync(bash, [script], {
      cwd: repo,
      encoding: "utf8",
      timeout: 10_000,
      env: {
        ...env,
        GITHUB_EVENT_NAME: event,
        GITHUB_REF: ref,
        GITHUB_SHA: sha,
        GITHUB_OUTPUT: output,
        RELEASE_TAG: tag,
        RELEASE_SHA: inputSha,
      },
    });
    assert.ifError(result.error);
    assert.equal(result.signal, null, description);
    const values = readFileSync(output, "utf8").trim();
    if (expected) {
      assert.equal(result.status, 0, `${description}: ${result.stderr}${result.stdout}`);
      assert.deepEqual(Object.fromEntries(values.split(/\r?\n/).map((line) => line.split("="))), expected, description);
    } else {
      assert.notEqual(result.status, 0, description);
      assert.equal(values, "", description);
    }
  }

  const release = { tag: "v1.2.3", sha: tagged, tag_object: tagObject };
  run("annotated tag object", { tag: release.tag, inputSha: tagObject }, release);
  run("peeled annotated tag", { tag: release.tag, inputSha: tagged }, release);
  run("lightweight pre-release tag", { tag: "v1.2.4-rc.1", inputSha: tagged },
    { tag: "v1.2.4-rc.1", sha: tagged, tag_object: tagged });
  run("manual rehearsal", { ref: "refs/heads/off-main", sha: offMain }, { tag: "", sha: offMain, tag_object: "" });
  run("pull request rehearsal", { event: "pull_request", ref: "refs/pull/42/merge", sha: offMain },
    { tag: "", sha: offMain, tag_object: "" });

  run("release input on a pull request", { event: "pull_request", tag: release.tag, inputSha: tagged });
  run("release dispatch on a branch other than main", { ref: "refs/heads/off-main", tag: release.tag, inputSha: tagged });
  run("release dispatch on a tag called main", { ref: "refs/tags/main", tag: release.tag, inputSha: tagged });
  run("tag without SHA", { tag: release.tag });
  run("SHA without tag", { inputSha: tagged });
  run("inexact SHA", { tag: release.tag, inputSha: tagged.slice(0, 7) });
  run("invalid tag name", { tag: "v1.2.3^{commit}", inputSha: tagged });
  run("missing tag", { tag: "v9.9.9", inputSha: tagged });
  run("mismatched tag and SHA", { tag: release.tag, inputSha: dispatch });
  run("tag outside main", { tag: "v1.2.5", inputSha: offMain });
  run("tag on main after the dispatch", { tag: "v1.2.6", inputSha: later });
});

/** The shell script of the step `name` in a job, as the runner would write it. */
function script(job, name) {
  const step = job.split(`      - name: ${name}\n`)[1]?.split(/\n      - /)[0];
  const body = step?.split("        run: |\n")[1];
  assert.ok(body, `Missing step ${name}`);
  return body.replaceAll(/^ {10}/gm, "");
}

test("a run that finds its release still a draft uploads the installers and ends in red", (t) => {
  const folder = mkdtempSync(join(tmpdir(), "spelaionssh-publish-"));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  for (const name of ["dist", "budgets", "notes", "bin"]) mkdirSync(join(folder, name));
  writeFileSync(join(folder, "dist/latest.json"), "{}");
  writeFileSync(join(folder, "budgets/budgets.md"), "## Performance budgets\n");
  writeFileSync(join(folder, "notes/notes.md"), "Notes\n");
  writeFileSync(join(folder, "publish.sh"), script(job(workflow("release"), "release"), "Make or complete the release"));
  // GitHub's program, over the state of one release in the file `release`: none, `true` (a
  // draft) or `false`. `gh` calls are functions of the script, so no program is written.
  writeFileSync(
    join(folder, "gh.sh"),
    `gh() {
  echo "$*" >> calls
  case "$1 $2" in
    "api "*) echo tag-object ;;
    "release view")
      [ -e release ] || { echo "release not found" >&2; return 1; }
      case "$*" in *isDraft*) cat release ;; *body*) echo "## Performance budgets" ;; esac ;;
    "release upload") [ -e release ] ;;
    "release create") echo true > release; [ -z "\${CREATE_FAILS:-}" ] ;;
    "release edit") case "$*" in *--draft=false*) echo false > release ;; esac ;;
    *) return 2 ;;
  esac
}
export -f gh
bash publish.sh
`,
  );
  const bash = process.platform === "win32" ? resolve(execFileSync("git", ["--exec-path"], { encoding: "utf8" }).trim(), "../../../bin/bash.exe") : "bash";
  const run = (env = {}) => {
    writeFileSync(join(folder, "calls"), "");
    const result = spawnSync(bash, ["gh.sh"], {
      cwd: folder,
      encoding: "utf8",
      timeout: 20_000,
      env: { ...process.env, RELEASE_TAG: "v1.2.3", EXPECTED_TAG_OBJECT: "tag-object", GH_REPO: "a/b", VERSION: "1.2.3", PRERELEASE: "false", ...env },
    });
    assert.ifError(result.error);
    return { status: result.status, said: result.stdout + result.stderr, calls: readFileSync(join(folder, "calls"), "utf8") };
  };
  const state = () => (existsSync(join(folder, "release")) ? readFileSync(join(folder, "release"), "utf8").trim() : "none");

  // The run that makes the draft and fails before publishing it.
  assert.notEqual(run({ CREATE_FAILS: "1" }).status, 0);
  assert.equal(state(), "true");
  // Run again: the installers go to it, it is left as it is, and the run says that nobody sees it.
  const again = run();
  assert.equal(again.status, 1, again.said);
  assert.match(again.calls, /^release upload v1\.2\.3 dist\/latest\.json --clobber$/m);
  assert.match(again.said, /::error::.*still a draft/);
  assert.equal(state(), "true");
  // Published, a run that completes it ends well.
  writeFileSync(join(folder, "release"), "false");
  const complete = run();
  assert.equal(complete.status, 0, complete.said);
  // And with no release the run makes it and publishes it.
  rmSync(join(folder, "release"));
  const first = run();
  assert.equal(first.status, 0, first.said);
  assert.match(first.calls, /^release create v1\.2\.3 --draft /m);
  assert.equal(state(), "false");
});

test("a release waits on the update signatures, not on an update installed end to end", () => {
  // SSH-259: the update test that built the app twice on each system is gone; the app's own
  // signature check runs in CI's tests (src-tauri/src/update.rs) and each build still verifies
  // its update artifacts against the key it gave the app.
  const release = workflow("release");
  assert.doesNotMatch(release, /^  update-test:$/m);
  assert.doesNotMatch(release, /update-e2e|--features update-test/);
  assert.match(job(release, "release"), /^    needs: \[version, app, manifest, budgets\]$/m);
  assert.match(job(release, "app"), /release\.mjs verify-artifacts dist /);
});
