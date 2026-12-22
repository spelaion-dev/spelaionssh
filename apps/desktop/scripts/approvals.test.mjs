// How a window follows the agents' calls waiting for the person's approval (src/approvals.ts,
// ADR-034), through the generated commands and events. An approval card that never shows leaves
// the agent waiting until its time runs out; one that never leaves asks about a call already over.
import assert from "node:assert/strict";
import { test } from "node:test";
import { followApprovals } from "../src/approvals.ts";

const settled = () => new Promise((done) => setImmediate(done));

/** What the page reaches of Tauri, with the approvals' core behind it: an event reaches the page
 *  only once its listener has registered, and both registering (`register`) and a list's answer
 *  (`answers`) take as long as the test says. A list is taken as it is when it is asked. */
function slowCore() {
  const core = { waiting: [], heard: new Map(), register: null, answers: [] };
  const callbacks = new Map();
  let next = 0;
  globalThis.window = {
    __TAURI_INTERNALS__: {
      transformCallback: (callback) => {
        next += 1;
        callbacks.set(next, callback);
        return next;
      },
      invoke: (command, args) => {
        switch (command) {
          case "waiting_approvals": {
            const taken = core.waiting;
            return new Promise((answered) => core.answers.push(() => answered(taken)));
          }
          case "plugin:event|listen":
            assert.equal(args.event, "approvals-changed");
            return new Promise((registered) => {
              core.register = () => {
                next += 1;
                core.heard.set(next, callbacks.get(args.handler));
                registered(next);
              };
            });
          case "plugin:event|unlisten":
            core.heard.delete(args.eventId);
            return Promise.resolve();
          default:
            throw new Error(`the approvals asked the core for ${command}`);
        }
      },
    },
    __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
  };
  core.now = (...ids) => {
    core.waiting = ids.map((id) => ({ id }));
    for (const heard of core.heard.values()) heard({ event: "approvals-changed", id: 0, payload: null });
  };
  core.answerAll = async () => {
    await settled();
    while (core.answers.length > 0) {
      core.answers.shift()();
      await settled();
    }
  };
  return core;
}

/** A window on `core`: the ids of the cards it shows. */
function windowOn(core) {
  const shown = { cards: [], stop: () => {} };
  shown.stop = followApprovals((waiting) => (shown.cards = waiting.map((call) => call.id)));
  return shown;
}

test("a call asked while the window was starting to listen is shown", async () => {
  const core = slowCore();
  const shown = windowOn(core);
  await core.answerAll();
  core.now("deploy"); // Announced to nobody here: the listener is not registered yet.
  core.register();
  await core.answerAll();
  assert.deepEqual(shown.cards, ["deploy"]);
});

test("a call that ended while the window was starting to listen leaves no card", async () => {
  const core = slowCore();
  core.now("deploy");
  const shown = windowOn(core);
  await core.answerAll();
  core.now();
  core.register();
  await core.answerAll();
  assert.deepEqual(shown.cards, []);
});

test("an older list that arrives last does not bring back a call already over", async () => {
  const core = slowCore();
  const shown = windowOn(core);
  await core.answerAll();
  core.register();
  await core.answerAll();
  core.now("deploy");
  core.now();
  const [older, newer] = core.answers.splice(0);
  newer();
  await settled();
  older();
  await settled();
  assert.deepEqual(shown.cards, []);
});

test("a window that closes stops listening", async () => {
  const core = slowCore();
  const shown = windowOn(core);
  core.register();
  await core.answerAll();
  assert.equal(core.heard.size, 1);
  shown.stop();
  await settled();
  assert.equal(core.heard.size, 0);
});
