// Port forwards' page logic (SSH-68): what each forward and state says, in both languages, and
// which can be stopped.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { test } from "node:test";
import { flatten, LOCALES } from "./check-i18n.mjs";
import { forwardStateText, forwardText, isRunning, ownerName, runningCount, runningForwardText } from "../src/forwards.ts";

const LOCAL = { kind: "local", port: 15432, toHost: "db", toPort: 5432 };
const REMOTE = { kind: "remote", port: 8080, toHost: "127.0.0.1", toPort: 3000 };
const DYNAMIC = { kind: "dynamic", port: 1080, toHost: null, toPort: null };
const KUBE = { via: "kubernetes", port: 18080, namespace: "web", target: { kind: "service", name: "api" }, toPort: 80 };
const run = (id, forward, state) => ({ id, owner: { kind: "connection", key: { folder: null, id: "db" } }, forward: { via: "server", forward }, state });
const cluster = (id, state) => ({ id, owner: { kind: "cluster", context: "prod" }, forward: KUBE, state });
const RUNS = [
  run(1, LOCAL, { kind: "opening" }),
  run(2, LOCAL, { kind: "listening", port: 15432 }),
  run(3, REMOTE, { kind: "listening", port: 8080 }),
  run(4, DYNAMIC, { kind: "failed", message: "127.0.0.1:1080 is in use" }),
  run(5, DYNAMIC, { kind: "stopped" }),
  cluster(6, { kind: "listening", port: 18080 }),
];

test("every forward and state is a sentence in English and Spanish, with its values", () => {
  const shown = [
    ...[LOCAL, REMOTE, DYNAMIC].flatMap((forward) => [forwardText(forward), forwardText({ ...forward, port: 0 })]),
    runningForwardText(KUBE),
    runningForwardText({ ...KUBE, port: 0 }),
    ...RUNS.map(forwardStateText),
  ];
  const fixed = ["title", "start", "stop", "clearFinished", "emptyTitle", "emptyText", "none", "startedOne", "startedMany", "add", "remove", "kind", "kindLocal", "kindRemote", "kindDynamic", "port", "toHost", "toPort", "help", "inherited", "invalid"];
  for (const locale of LOCALES) {
    const texts = flatten(JSON.parse(readFileSync(resolve(import.meta.dirname, `../src/locales/${locale}/shell.json`), "utf8")));
    for (const part of shown) {
      assert.ok(texts[part.key], `${locale}: ${part.key}`);
      for (const name of Object.keys(part.values)) assert.ok(texts[part.key].includes(`{{${name}}}`), `${locale}: ${part.key} {{${name}}}`);
    }
    for (const key of fixed) assert.ok(texts[`forwards.${key}`], `${locale}: forwards.${key}`);
  }
});

test("a forward says where it listens and where it goes; the server's for a remote one", () => {
  assert.deepEqual(forwardText(LOCAL), { key: "forwards.local", values: { port: "15432", to: "db:5432" } });
  assert.equal(forwardText({ ...LOCAL, port: 0 }).key, "forwards.localAny");
  assert.deepEqual(forwardText(DYNAMIC).values, { port: "1080" });
  assert.equal(forwardStateText(RUNS[2]).key, "forwards.state.listeningRemote");
  assert.deepEqual(forwardStateText(RUNS[3]).values, { message: "127.0.0.1:1080 is in use" }, "the core's reason as it is");
});

test("a cluster's forward says its target, namespace and port, and is named by its context", () => {
  assert.deepEqual(runningForwardText(KUBE), { key: "forwards.kubernetes", values: { target: "service/api", to: "80", namespace: "web", port: "18080" } });
  assert.equal(runningForwardText({ ...KUBE, port: 0 }).key, "forwards.kubernetesAny");
  assert.equal(forwardStateText(RUNS[5]).key, "forwards.state.listening", "kubectl listens on this computer");
  assert.deepEqual(RUNS.map(ownerName), ["db", "db", "db", "db", "db", "prod"]);
});

test("only a forward that is opening or listening can be stopped, and only those count", () => {
  assert.deepEqual(RUNS.map(isRunning), [true, true, true, false, false, true]);
  assert.equal(runningCount(RUNS), 4);
});
