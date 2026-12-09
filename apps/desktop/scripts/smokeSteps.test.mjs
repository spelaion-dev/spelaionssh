// The smoke test's step selection (SSH-194): smoke/steps.mjs, and smoke/run.mjs's own list read
// through `--list`, which starts nothing.
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { StepError, listText, numberSteps, parseStepArguments, planText, selectSteps } from "../smoke/steps.mjs";

const run = join(import.meta.dirname, "..", "smoke", "run.mjs");

const STEPS = [
  { name: "add a connection" },
  { name: "accept the key", needs: ["add a connection"] },
  { name: "open a session", needs: ["accept the key"] },
  { name: "open a team folder" },
  { name: "trust the team folder", needs: ["open a team folder"] },
  { name: "restart", needs: ["open a session"] },
];
const steps = numberSteps(STEPS);
const names = (selection) => selectSteps(steps, parseStepArguments(selection)).run.map((step) => step.name);

test("the command line's flags, and the mistakes in it", () => {
  const selection = parseStepArguments(["--from", "team", "--only", "a", "--only", "b", "--skip", "c", "--list"]);
  assert.deepEqual(
    { list: selection.list, from: selection.from, only: selection.only, skip: selection.skip, active: selection.active },
    { list: true, from: "team", only: ["a", "b"], skip: ["c"], active: true },
  );
  assert.equal(parseStepArguments([]).active, false);
  assert.equal(parseStepArguments(["--list"]).active, false);
  for (const wrong of [["--only"], ["--only", "--skip", "x"], ["--from", "a", "--from", "b"], ["--fast"], ["screenshots"]]) {
    assert.throws(() => parseStepArguments(wrong), StepError, wrong.join(" "));
  }
});

test("a need names an earlier step by its whole name", () => {
  assert.throws(() => numberSteps([{ name: "a", needs: ["b"] }, { name: "b" }]), /not an earlier step/);
  assert.throws(() => numberSteps([{ name: "a" }, { name: "b", needs: ["a connection"] }]), /no step's name/);
  assert.throws(() => numberSteps([{ name: "a" }, { name: "a" }]), /two steps are named "a"/);
});

test("with no flag every step runs, in order", () => {
  assert.deepEqual(names([]), STEPS.map((step) => step.name));
});

test("a step chosen alone brings what it needs, and what that needs, in the list's order", () => {
  const chosen = selectSteps(steps, parseStepArguments(["--only", "restart"]));
  assert.deepEqual(chosen.run.map((step) => step.name), ["add a connection", "accept the key", "open a session", "restart"]);
  assert.equal(chosen.reasons.get(steps[0]), 'needed by #2 "accept the key"');
  assert.equal(chosen.reasons.has(steps[5]), false);
  assert.match(planText(steps, chosen, "Step selection"), /4 of 6 steps run, 2 left out\.[\s\S]*run as well:\n {4}#1 "add a connection": needed by #2/);
});

test("--from, --only together, --skip, a number and a regular expression", () => {
  // From the team folder on, and restart's needs with it.
  assert.deepEqual(names(["--from", "open a team"]), ["add a connection", "accept the key", "open a session", "open a team folder", "trust the team folder", "restart"]);
  assert.deepEqual(names(["--from", "trust", "--only", "2"]), ["add a connection", "accept the key", "open a session", "open a team folder", "trust the team folder", "restart"]);
  assert.deepEqual(names(["--skip", "/^(restart|trust)/"]), ["add a connection", "accept the key", "open a session", "open a team folder"]);
  assert.deepEqual(names(["--only", "TEAM FOLDER"]), ["open a team folder", "trust the team folder"]);
});

test("a name that matches nothing lists every step; --from must name one; a skipped need is refused", () => {
  assert.throws(() => names(["--only", "no such step"]), (error) => error instanceof StepError && error.message.includes("matches no step") && error.message.includes("  6  restart"));
  assert.throws(() => names(["--from", "open"]), /matches 2 steps/);
  assert.throws(() => names(["--only", "restart", "--skip", "accept"]), /needs #2 "accept the key", which --skip leaves out/);
  assert.throws(() => names(["--only", "/[/"]), /not a regular expression/);
});

test("--list shows each step's number and what it needs", () => {
  assert.equal(listText(steps).split("\n")[2], "  3  open a session  [needs #2]");
});

test("smoke/run.mjs lists its steps and refuses a wrong name before it starts anything", () => {
  const listed = spawnSync(process.execPath, [run, "--list"], { encoding: "utf8" });
  assert.equal(listed.status, 0, listed.stderr);
  const lines = listed.stdout.trimEnd().split("\n");
  assert.ok(lines.length >= 30, listed.stdout);
  assert.match(lines[0], /^ {2}1 {2}add a connection$/);
  const wrong = spawnSync(process.execPath, [run, "--only", "no step is called this"], { encoding: "utf8" });
  assert.equal(wrong.status, 2);
  assert.match(wrong.stderr, /matches no step/);
});

test("the CDP driver refuses a port that already answers, before it starts the app", async () => {
  // Another session's app on the same port would be the one driven (SSH-194).
  const { createServer } = await import("node:http");
  const { cdp } = await import("../smoke/drivers.mjs");
  const server = createServer((request, response) => {
    response.setHeader("content-type", "application/json");
    response.end(JSON.stringify({ Browser: "Edg/140 (someone else's)" }));
  });
  await new Promise((listening) => server.listen(0, "127.0.0.1", listening));
  const { port } = server.address();
  const app = join(import.meta.dirname, "no-such-app.exe");
  try {
    // A missing app would make spawn fail: the refusal must come first, and name the port.
    await assert.rejects(cdp({ app, env: {}, port, log: () => {} }), (error) => {
      assert.ok(error.message.includes(`port ${port} already answers (Edg/140 (someone else's))`), error.message);
      return true;
    });
  } finally {
    server.close();
  }
});
