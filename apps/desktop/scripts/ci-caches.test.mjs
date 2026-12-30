// The caches that .github/workflows/caches.yml leaves in `main` are the ones that the jobs of ci.yml
// look for: the same key, and the same things built. When they are not, nothing fails there, and
// the merge queue goes back to building every dependency from nothing.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

/** A file of .github as text, without the lines that are a comment. */
const read = (path) =>
  readFileSync(new URL(`../../../.github/${path}`, import.meta.url), "utf8").replaceAll("\r\n", "\n").replaceAll(/^ *#.*\n/gm, "");
const ci = read("workflows/ci.yml");
const caches = read("workflows/caches.yml");
const build = read("actions/build-caches/action.yml");

/** The jobs of ci.yml that start from a Rust cache, by their name. */
const jobs = new Map(
  ci.split("\njobs:\n")[1].split(/^  (?=[\w-]+:\n)/m).filter((job) => job.includes("Swatinem/rust-cache@")).map((job) => [job.match(/^[\w-]+/)[0], job]),
);
/** The steps of a job, or of the action. */
const steps = (text) => text.split(/^ +- (?=(?:name|uses|run|id|if|working-directory): )/m).slice(1);
/** The commands of a job or of a step, one in each line. */
const commands = (text) =>
  [...text.matchAll(/^( *)(?:- )?run: (?:\|\n((?:\1 .*\n|\n)*)|(.+))/gm)].flatMap(([, , block, line]) => (block ?? line).split("\n")).map((line) => line.trim());
/** The steps of the action that are for a job of ci.yml. */
const stepsFor = (job) => steps(build).filter((step) => step.includes(`inputs.job == '${job}'`));
const sorted = (all) => [...new Set(all)].sort();

test("each job that starts from a Rust cache has one built for it, on each system but macOS", () => {
  assert.deepEqual([...jobs.keys()].sort(), ["rust", "servers", "smoke"]);
  const rows = [...caches.matchAll(/- \{ job: (\w+), system: \w+, os: ([\w-]+) \}/g)].map(([, job, os]) => `${job} ${os}`);
  const wanted = [...jobs].flatMap(([name, job]) => sorted(job.match(/(?:ubuntu|windows)-[\w.]+/g)).map((os) => `${name} ${os}`));
  assert.deepEqual(rows.sort(), wanted.sort());
});

// Git for Windows' Bash, even if a WSL launcher appears first on PATH.
const bash = process.platform === "win32" ? resolve(execFileSync("git", ["--exec-path"], { encoding: "utf8" }).trim(), "../../../bin/bash.exe") : "bash";

/** Runs what a step says in a shell, in `cwd`, and returns what it leaves in the file of `variable`. */
const said = (script, cwd, variable) => {
  const folder = mkdtempSync(join(tmpdir(), "spelaionssh-caches-"));
  try {
    const file = join(folder, "said").replaceAll("\\", "/");
    writeFileSync(file, "");
    execFileSync(bash, ["-eo", "pipefail", "-c", script], { cwd, stdio: "pipe", env: { ...process.env, [variable]: file, MSYS_NO_PATHCONV: "1" } });
    return readFileSync(file, "utf8").trim();
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
};

test("the key is the same: the variables, the versions and the names", () => {
  // The action takes them from ci.yml, before anything that looks at them. caches.yml has none: it
  // is read from `main`, where they could be the ones of a version ago.
  const variables = ci.split("\nenv:\n")[1].split(/^\w/m)[0].split("\n").filter(Boolean).map((line) => line.trim().replace(": ", "="));
  assert.ok(variables.includes("RUSTFLAGS=-D warnings"));
  const root = fileURLToPath(new URL("../../../", import.meta.url));
  assert.deepEqual(said(commands(steps(build)[0]).join("\n"), root, "GITHUB_ENV").split("\n"), variables);
  assert.doesNotMatch(caches, /^ *env:/m);
  for (const action of ["Swatinem/rust-cache", "dtolnay/rust-toolchain", "actions/setup-node", "actions/checkout"]) {
    const versions = (text) => sorted([...text.matchAll(new RegExp(`${action}@(\\w+)`, "g"))].map(([, version]) => version));
    assert.equal(versions(caches + build).length, 1, action);
    assert.deepEqual(versions(caches + build), versions(ci), action);
  }
  const toolchains = (text) => sorted([...text.matchAll(/toolchain: ([\d.]+)/g)].map(([, version]) => version));
  assert.equal(toolchains(build).length, 1);
  assert.deepEqual(toolchains(build), toolchains(ci));
  // A variable of a job or of a step would be part of its key, and only of its own.
  for (const text of [...jobs.values(), build]) assert.doesNotMatch(text, /^ +(?:CARGO|RUST|CC|CFLAGS|CXX|CMAKE)\w*:/m);
  // The name of the job is in the key unless it is given another.
  for (const [name, job] of jobs) assert.doesNotMatch(steps(job).find((step) => step.includes("Swatinem/rust-cache@")), /^ +(?:shared-key|key|add-\S+|env-vars|workspaces|cache-\S+):/m, name);
  assert.match(build, /^        shared-key: \$\{\{ inputs\.job \}\}$/m);
});

test("what is built is what the job builds, on the same systems, and nothing of it is run", () => {
  const cargoOrNpm = (line) => /^(?:cargo|npm) /.test(line);
  const by = (all) => sorted(all.flatMap((step) => commands(`      ${step}`).filter(cargoOrNpm).map((line) => `${line}${step.includes("runner.os == 'Linux'") ? " (Linux)" : ""}`)));
  for (const [name, job] of jobs) {
    const built = by(stepsFor(name));
    for (const line of built) assert.match(line, /^cargo (?:build|check|clippy|install) |^cargo test .* --no-run(?: \(Linux\))?$|^npm (?:ci|run smoke:build)$/);
    // As the job says it, but only built.
    const wanted = by(steps(job))
      .filter((line) => !/^npm run smoke(?: |$)/.test(line))
      .map((line) => (line.startsWith("cargo test ") && !line.includes(" --no-run") ? line.replace(/(?= \(Linux\)$|$)/, " --no-run") : line.replace(/^cargo run /, "cargo build ")));
    assert.deepEqual(built, sorted(wanted), `"${name}" of ci.yml builds something else than .github/actions/build-caches/action.yml: change it there too`);
  }
});

test("the system's libraries are the same", () => {
  const libraries = (text) => sorted(text.match(/\blib[\w.-]+-dev\b/g));
  assert.ok(libraries(build).length > 5);
  for (const [name, job] of jobs) assert.deepEqual(libraries(job), libraries(build), name);
});

test("the caches are the ones of main once it has caches.yml, and dev's own until then", (t) => {
  const step = steps(ci).find((text) => text.startsWith("id: caches\n"));
  const script = commands(step).join("\n");
  const folder = mkdtempSync(join(tmpdir(), "spelaionssh-caches-"));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const git = (...args) => execFileSync("git", ["-c", "user.name=t", "-c", "user.email=t@localhost", "-c", "commit.gpgsign=false", ...args], { cwd: folder, stdio: "pipe" });
  const prefix = () => said(script, folder, "GITHUB_OUTPUT");
  git("init", "--quiet");
  // Its own branch has the file from the start: `main` is the one that counts.
  mkdirSync(join(folder, ".github", "workflows"), { recursive: true });
  git("commit", "--quiet", "--allow-empty", "-m", "main");
  git("update-ref", "refs/remotes/origin/main", "HEAD");
  writeFileSync(join(folder, ".github", "workflows", "caches.yml"), "name: Caches\n");
  git("add", ".github");
  git("commit", "--quiet", "-m", "dev");
  assert.equal(prefix(), "prefix=v0-rust");
  git("update-ref", "refs/remotes/origin/main", "HEAD");
  assert.equal(prefix(), "prefix=main-rust");

  // Each one is saved in one place: by the pushes to `dev`, or by caches.yml.
  assert.match(build, /prefix-key: \$\{\{ inputs\.rehearsal == 'true' && 'v0-rust' \|\| 'main-rust' \}\}/);
  assert.equal(ci.match(/save-if: .*github\.event_name == 'push' && .*needs\.changes\.outputs\.rust-caches == 'v0-rust'/g).length, jobs.size);
  assert.equal(ci.match(/prefix-key: .*needs\.changes\.outputs\.rust-caches \}\}$/gm).length, jobs.size);
  for (const [name, job] of jobs) assert.match(job, /^    needs: changes$/m, name);
  assert.match(ci, /^      rust-caches: \$\{\{ steps\.caches\.outputs\.prefix \}\}$/m);
  // The step reads what `main` has, so the whole history is there.
  assert.match(ci.split("\n  fmt:\n")[0], /^          fetch-depth: 0$/m);
});
