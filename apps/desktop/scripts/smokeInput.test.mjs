// The smoke test's keys over CDP (SSH-287): smoke/drivers.mjs's `inputAnswered` takes a screenshot
// for keys the page holds, and never sends them twice.
import { test } from "node:test";
import assert from "node:assert/strict";
import { inputAnswered } from "../smoke/drivers.mjs";

/** A call answered when `release` is called, counting how often it was sent. */
function heldCall() {
  const call = { sent: 0, release: null, fail: null };
  call.send = () => {
    call.sent += 1;
    return new Promise((resolve, reject) => {
      call.release = resolve;
      call.fail = reject;
    });
  };
  return call;
}

test("keys answered at once take no screenshot and log nothing", async () => {
  const logged = [];
  let shots = 0;
  let sent = 0;
  const result = await inputAnswered(
    "CDP Input.insertText",
    async () => {
      sent += 1;
      return { ok: true };
    },
    async () => {
      shots += 1;
    },
    (line) => logged.push(line),
    50,
  );
  assert.deepEqual(result, { ok: true });
  assert.equal(sent, 1);
  assert.equal(shots, 0);
  assert.deepEqual(logged, []);
});

test("keys held until a screenshot is taken are answered then, sent once", async () => {
  const call = heldCall();
  const logged = [];
  let shots = 0;
  const result = await inputAnswered(
    "CDP Input.insertText",
    call.send,
    async () => {
      shots += 1;
      call.release({ ok: true });
    },
    (line) => logged.push(line),
    20,
  );
  assert.deepEqual(result, { ok: true });
  assert.equal(call.sent, 1);
  assert.equal(shots, 1);
  assert.deepEqual(logged, [
    "CDP Input.insertText unanswered after 20 ms: a screenshot taken for the page",
    "CDP Input.insertText answered after the screenshot",
  ]);
});

test("keys never answered fail with the call's own error, after one screenshot, sent once", async () => {
  const call = heldCall();
  let shots = 0;
  const failing = inputAnswered(
    "CDP Input.dispatchKeyEvent",
    call.send,
    async () => {
      shots += 1;
      setTimeout(() => call.fail(new Error("CDP Input.dispatchKeyEvent did not answer")), 10);
    },
    () => {},
    20,
  );
  await assert.rejects(failing, /CDP Input.dispatchKeyEvent did not answer/);
  assert.equal(call.sent, 1);
  assert.equal(shots, 1);
});

test("a screenshot that fails is logged, and the keys are still waited for", async () => {
  const call = heldCall();
  const logged = [];
  const answered = inputAnswered(
    "CDP Input.insertText",
    call.send,
    async () => {
      setTimeout(() => call.release({ ok: true }), 10);
      throw new Error("no page");
    },
    (line) => logged.push(line),
    20,
  );
  assert.deepEqual(await answered, { ok: true });
  assert.equal(call.sent, 1);
  assert.ok(logged.includes("the screenshot failed: no page"));
});

test("a call that fails at once fails as it did, with no screenshot", async () => {
  let shots = 0;
  await assert.rejects(
    inputAnswered(
      "CDP Input.insertText",
      async () => {
        throw new Error("no element");
      },
      async () => {
        shots += 1;
      },
      () => {},
      50,
    ),
    /no element/,
  );
  assert.equal(shots, 0);
});
