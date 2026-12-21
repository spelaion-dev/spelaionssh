// The transfers panel's logic (SSH-55): every state as text in both languages, progress that is
// never invented, what each state offers, and the queue kept as the core announces it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { actions, activeCount, baseName, hasProblems, isFinished, problemText, progress, QueueKeeper, speedText, stateText, withChange } from "../src/transfers.ts";

const STATES = [
  { kind: "queued", waiting: { kind: "inLine" } },
  { kind: "queued", waiting: { kind: "noFreeSession", message: "the server allows no more sessions" } },
  { kind: "running", done: 1536, total: 4096, bytesPerSecond: 2048 },
  { kind: "running", done: 1536, total: null, bytesPerSecond: 2048 },
  { kind: "paused", done: 1024, total: 4096 },
  { kind: "paused", done: 1024, total: null },
  { kind: "done", bytes: 4096, files: 3, sync: null },
  { kind: "done", bytes: 4096, files: 1, sync: null },
  { kind: "failed", failure: { kind: "other", message: "/srv/a: permission denied" } },
  { kind: "cancelled" },
  { kind: "failed", failure: { kind: "connectionLost", path: "/srv/b.spelaion-part", server: "web" } },
  { kind: "failed", failure: { kind: "channelClosed", path: "/srv/c", server: "web" } },
  { kind: "done", bytes: 4096, files: 2, sync: { deleted: 1, skipped: 0, timesNotKept: 0 } },
  { kind: "done", bytes: 4096, files: 1, sync: { deleted: 0, skipped: 2, timesNotKept: 1 } },
  { kind: "failed", failure: { kind: "syncInPart", failed: 3 } },
];

const locale = (lang) => JSON.parse(readFileSync(new URL(`../src/locales/${lang}/shell.json`, import.meta.url), "utf8"));
const lookup = (tree, key) => key.split(".").reduce((node, part) => node?.[part], tree);

test("every state is a sentence in English and Spanish, with every value it names", () => {
  for (const lang of ["en", "es"]) {
    const tree = locale(lang);
    for (const state of STATES) {
      const { key, values } = stateText(state, lang);
      const text = lookup(tree, key);
      assert.equal(typeof text, "string", `${lang} ${key}`);
      for (const name of text.matchAll(/{{(\w+)}}/g)) assert.ok(name[1] in values, `${lang} ${key} ${name[1]}`);
    }
  }
  assert.equal(stateText(STATES[2], "en").values.speed, speedText(2048, "en"));
  assert.equal(stateText(STATES[8], "en").values.message, "/srv/a: permission denied", "the core's message as it is");
  // A lost connection and a closed channel name the file and the server, in either language.
  for (const lang of ["en", "es"]) {
    for (const state of [STATES[10], STATES[11]]) {
      const { key, values } = stateText(state, lang);
      assert.notEqual(key, "transfers.state.failed", `${lang}: said in the page's language`);
      assert.deepEqual(values, { path: state.failure.path, server: state.failure.server });
    }
  }
});

test("a synchronisation says what it deleted, and what it did not do as listed", () => {
  assert.equal(stateText(STATES[12], "en").key, "transfers.state.syncDone");
  assert.deepEqual(stateText(STATES[13], "en").values, { files: "1", deleted: "0", skipped: "2", times: "1", bytes: "4.0 KiB" });
  assert.deepEqual(STATES.map(hasProblems).flatMap((has, at) => (has ? [at] : [])), [13, 14], "only those that left some");
  for (const lang of ["en", "es"]) {
    for (const what of [{ kind: "changed" }, { kind: "notEmpty" }, { kind: "timeNotKept" }, { kind: "failed", message: "denied" }]) {
      const { key, values } = problemText({ path: "a/b", what });
      const text = lookup(locale(lang), key);
      assert.equal(typeof text, "string", `${lang} ${key}`);
      for (const name of text.matchAll(/{{(\w+)}}/g)) assert.ok(name[1] in values, `${lang} ${key} ${name[1]}`);
    }
  }
});

test("progress is what is known, never invented", () => {
  assert.equal(progress(STATES[2]), 1536 / 4096);
  assert.equal(progress(STATES[3]), null, "a folder whose size is not known yet");
  assert.equal(progress(STATES[0]), null);
  assert.equal(progress(STATES[6]), 1);
  assert.equal(progress({ kind: "running", done: 0, total: 0, bytesPerSecond: 0 }), 1, "an empty file");
});

test("each state offers only what the core can do to it", () => {
  assert.deepEqual(actions(STATES[2]), { pause: true, resume: false, retry: false, cancel: true });
  assert.deepEqual(actions(STATES[4]), { pause: false, resume: true, retry: false, cancel: true });
  assert.deepEqual(actions(STATES[8]), { pause: false, resume: false, retry: true, cancel: false });
  assert.deepEqual(actions(STATES[6]), { pause: false, resume: false, retry: false, cancel: false });
  assert.deepEqual(actions(STATES[9]), { pause: false, resume: false, retry: false, cancel: false });
  assert.deepEqual(STATES.filter(isFinished).map((s) => s.kind), ["done", "done", "failed", "cancelled", "failed", "failed", "done", "done", "failed"]);
});

test("the queue changes as the core says, and a transfer it does not know lists it again", () => {
  const transfer = (id, state) => ({ id, connection: { folder: null, id: "web" }, direction: "download", remote: `/srv/${id}`, local: `C:\\Downloads\\${id}`, state });
  const list = [transfer(1, STATES[2]), transfer(2, STATES[0]), transfer(3, STATES[6])];
  assert.equal(activeCount(list), 2);
  const changed = withChange(list, 2, STATES[9]);
  assert.equal(changed[1].state.kind, "cancelled");
  assert.equal(list[1].state.kind, "queued", "the old list is not changed");
  assert.equal(activeCount(changed), 1);
  assert.equal(withChange(list, 9, STATES[0]), null);
  assert.equal(baseName("/var/log/"), "log");
  assert.equal(baseName("C:\\Users\\ana\\Downloads\\site"), "site");
  assert.equal(baseName("/"), "/");
});

test("listings and changes that cross never bring back an older state", () => {
  const transfer = (id, state) => ({ id, connection: { folder: null, id: "web" }, direction: "download", remote: `/srv/${id}`, local: `/tmp/${id}`, state });
  const keeper = new QueueKeeper();
  const first = keeper.asking();
  assert.ok(keeper.answered(first, []));
  // A transfer this window has not listed: queued, running and failed in quick succession.
  assert.equal(keeper.changed(4, STATES[0]), "list");
  const a = keeper.asking();
  assert.equal(keeper.changed(4, STATES[2]), "list");
  const b = keeper.asking();
  assert.equal(keeper.changed(4, STATES[8]), "list");
  const c = keeper.asking();
  // The latest answer was taken before the failure reached the queue: the failure still wins.
  assert.ok(keeper.answered(c, [transfer(4, STATES[2])]));
  assert.equal(keeper.list[0].state.kind, "failed");
  // Older answers arriving later are dropped.
  assert.equal(keeper.answered(a, [transfer(4, STATES[0])]), false);
  assert.equal(keeper.answered(b, [transfer(4, STATES[2])]), false);
  assert.equal(keeper.list[0].state.kind, "failed");
  // Once listed, a change is applied where it is.
  assert.equal(keeper.changed(4, STATES[9]), "changed");
  assert.equal(keeper.list[0].state.kind, "cancelled");
});
