// How the page follows something the core keeps and only says has changed (a run of the command
// runner): nothing the core did while the page was starting to listen is missed, and an older
// answer never replaces a newer one. Registering a listener and reading are both questions to the
// core, which answers them on its own time: here, when the test says.
import assert from "node:assert/strict";
import { test } from "node:test";
import { followChanges, inOrder, onceListening } from "../src/follow.ts";

const settled = () => new Promise((done) => setImmediate(done));

/** A core with one value. A listener hears only what changes once it is registered; a read takes
 *  the value as it is when it is asked, and its answer arrives when the test lets it. */
function slowCore(value) {
  const core = {
    value,
    stopped: 0,
    answers: [],
    heard: null,
    register: null,
    listen: (changed) =>
      new Promise((registered) => {
        core.register = () => {
          core.heard = changed;
          registered(() => {
            core.stopped += 1;
            core.heard = null;
          });
        };
      }),
    read: () => {
      const taken = core.value;
      return new Promise((answered) => core.answers.push(() => answered(taken)));
    },
    change: (next) => {
      core.value = next;
      core.heard?.();
    },
    answerAll: async () => {
      while (core.answers.length > 0) {
        core.answers.shift()();
        await settled();
      }
    },
  };
  return core;
}

test("a change made while the listener is being registered is not missed", async () => {
  const core = slowCore("running");
  const shown = [];
  followChanges(core.listen, core.read, (now) => shown.push(now));
  await core.answerAll();
  core.change("ended"); // Announced to nobody here: the listener is not registered yet.
  core.register();
  await settled();
  await core.answerAll();
  assert.equal(shown.at(-1), "ended");
});

test("an older answer that arrives last puts nothing back", async () => {
  const core = slowCore("connecting");
  const shown = [];
  followChanges(core.listen, core.read, (now) => shown.push(now));
  core.register();
  await settled();
  await core.answerAll();
  core.change("running");
  core.change("ended");
  const [older, newer] = core.answers;
  newer();
  await settled();
  older();
  await settled();
  assert.equal(shown.at(-1), "ended");
});

test("what is shown keeps up while changes keep coming: an answer is not dropped because a newer one was asked for", async () => {
  const core = slowCore(0);
  const shown = [];
  followChanges(core.listen, core.read, (now) => shown.push(now));
  core.register();
  await settled();
  await core.answerAll();
  core.change(1);
  core.change(2);
  core.answers.shift()();
  await settled();
  assert.equal(shown.at(-1), 1);
  await core.answerAll();
  assert.equal(shown.at(-1), 2);
});

test("a read the core refuses changes nothing", async () => {
  const shown = [];
  followChanges(async () => () => {}, async () => undefined, (now) => shown.push(now));
  await settled();
  assert.deepEqual(shown, []);
});

test("once it stops, the listener is let go and an answer on its way is not applied", async () => {
  const core = slowCore("running");
  const shown = [];
  const stop = followChanges(core.listen, core.read, (now) => shown.push(now));
  core.register();
  await settled();
  await core.answerAll();
  const before = shown.length;
  core.change("ended");
  stop();
  await core.answerAll();
  assert.equal(shown.length, before);
  assert.equal(core.stopped, 1);
});

test("a read asked for elsewhere too is asked once the listener has registered, then at each change", async () => {
  const core = slowCore("before");
  const read = [];
  const stop = onceListening(core.listen, () => read.push(core.value));
  core.change("while it was starting to listen");
  core.register();
  await settled();
  assert.equal(read.at(-1), "while it was starting to listen");
  core.change("after");
  assert.equal(read.at(-1), "after");
  stop();
  await settled();
  assert.equal(core.stopped, 1);
});

test("a page that stops before its listener has registered reads nothing", async () => {
  const core = slowCore("tabs given once");
  const read = [];
  const stop = onceListening(core.listen, () => read.push(core.value));
  stop();
  core.register();
  await settled();
  assert.deepEqual(read, []);
  assert.equal(core.stopped, 1);
});

test("of two reads that overlap, the older answer never replaces the newer one", () => {
  const asked = inOrder();
  const older = asked();
  const newer = asked();
  assert.equal(newer(), true);
  assert.equal(older(), false);
});

test("an older answer that arrives first is applied, and then the newer one", () => {
  const asked = inOrder();
  const older = asked();
  const newer = asked();
  assert.equal(older(), true);
  assert.equal(newer(), true);
});
