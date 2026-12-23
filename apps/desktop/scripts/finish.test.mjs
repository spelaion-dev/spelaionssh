// How a session's work is seen to end (src/finish.ts, SSH-307, TERM-15).
import assert from "node:assert/strict";
import { test } from "node:test";
import { FinishWatch, QUIET_MS, shellMark } from "../src/finish.ts";
import { Feed, SLICE_BYTES } from "../src/terminalFeed.ts";

/** A watch with a clock of its own; `told` is what it told. */
function started({ watching = true, inView = false } = {}) {
  let now = 0;
  let timers = [];
  const told = [];
  const watch = new FinishWatch({
    now: () => now,
    after: (ms, run) => {
      const timer = { at: now + ms, run };
      timers.push(timer);
      return () => (timers = timers.filter((other) => other !== timer));
    },
    finished: (how) => told.push(how),
  });
  watch.watch(watching);
  watch.look(inView);
  const pass = (ms) => {
    const until = now + ms;
    for (;;) {
      const next = timers.filter((timer) => timer.at <= until).sort((a, b) => a.at - b.at)[0];
      if (!next) break;
      timers = timers.filter((timer) => timer !== next);
      now = next.at;
      next.run();
    }
    now = until;
  };
  return { watch, told, pass, timers: () => timers.length };
}

test("only a mark's letter is read", () => {
  assert.equal(shellMark("A"), "prompt");
  assert.equal(shellMark("A;cl=m;aid=12"), "prompt");
  assert.equal(shellMark("C;cmdline_url=mysql%20-psecret"), "started");
  assert.equal(shellMark("D"), "ended");
  assert.equal(shellMark("D;1"), "ended");
  for (const other of ["", "B", "P;k=i", "Done", "c", " D", "AC"]) assert.equal(shellMark(other), null, other);
});

test("a shell's marks tell the end of the command, once", () => {
  const { watch, told, pass } = started();
  watch.mark("C", false);
  watch.output();
  pass(10 * QUIET_MS);
  assert.deepEqual(told, [], "a command its shell says is running is not over for being silent");
  watch.mark("D;0", false);
  watch.mark("A", false);
  assert.deepEqual(told, ["finished"]);
  watch.mark("C", false);
  watch.mark("D;0", false);
  assert.deepEqual(told, ["finished"], "asked once, told once");
});

test("a watch started while the command runs hears its end, its start seen or not", () => {
  const seen = started({ watching: false });
  seen.watch.mark("C", false);
  seen.watch.watch(true);
  seen.watch.mark("D", false);
  assert.deepEqual(seen.told, ["finished"]);

  const unseen = started();
  unseen.watch.mark("D", false);
  assert.deepEqual(unseen.told, ["finished"]);
});

test("a prompt drawn again is no command's end", () => {
  const { watch, told } = started({ watching: false });
  watch.mark("A", false);
  watch.watch(true);
  // An empty line: bash's and zsh's integrations mark an end and a prompt again.
  watch.mark("D", false);
  watch.mark("A", false);
  assert.deepEqual(told, []);
  watch.mark("C", false);
  // A shell that marks starts and prompts, but no ends.
  watch.mark("A", false);
  assert.deepEqual(told, ["finished"]);
});

test("what a rebuilt view replays ends nothing, and says where the shell is", () => {
  const { watch, told } = started();
  watch.mark("C", true);
  watch.mark("D", true);
  watch.mark("A", true);
  watch.mark("C", true);
  assert.deepEqual(told, []);
  watch.mark("D", false);
  assert.deepEqual(told, ["finished"]);
});

test("with no marks, output that stops is told as quiet, not as finished", () => {
  const { watch, told, pass } = started();
  watch.output();
  pass(QUIET_MS - 1);
  watch.output();
  pass(QUIET_MS - 1);
  assert.deepEqual(told, []);
  pass(1);
  assert.deepEqual(told, ["quiet"]);
  watch.output();
  pass(5 * QUIET_MS);
  assert.deepEqual(told, ["quiet"]);
});

test("a command that has said nothing since the watch started is still waited for", () => {
  const { watch, told, pass } = started();
  pass(100 * QUIET_MS);
  assert.deepEqual(told, []);
  watch.output();
  pass(QUIET_MS);
  assert.deepEqual(told, ["quiet"]);
});

test("silence in front of the person is not told, then or once they leave", () => {
  const { watch, told, pass } = started({ inView: true });
  watch.output();
  pass(2 * QUIET_MS);
  watch.look(false);
  pass(2 * QUIET_MS);
  assert.deepEqual(told, []);
  watch.output();
  pass(QUIET_MS);
  assert.deepEqual(told, ["quiet"]);
});

test("output just before the person leaves counts, and coming back stops the count", () => {
  const { watch, told, pass } = started({ inView: true });
  watch.output();
  pass(QUIET_MS - 10);
  watch.look(false);
  watch.look(true);
  pass(QUIET_MS);
  assert.deepEqual(told, []);
  watch.output();
  pass(1_000);
  watch.look(false);
  pass(QUIET_MS - 1_001);
  assert.deepEqual(told, []);
  pass(1);
  assert.deepEqual(told, ["quiet"]);
});

test("a session nobody asked about tells nothing, whatever it sends", () => {
  const { watch, told, pass, timers } = started({ watching: false });
  for (const data of ["C", "D;0", "A", "C", "D;137;secret"]) watch.mark(data, false);
  const silent = started({ watching: false });
  silent.watch.output();
  watch.output();
  assert.equal(silent.timers() + timers(), 0);
  pass(5 * QUIET_MS);
  silent.pass(5 * QUIET_MS);
  assert.deepEqual([...told, ...silent.told], []);
});

test("a watch taken back, or whose terminal is gone, tells nothing", () => {
  const back = started();
  back.watch.output();
  back.watch.watch(false);
  back.pass(5 * QUIET_MS);
  const gone = started();
  gone.watch.output();
  gone.watch.stop();
  gone.watch.mark("D", false);
  assert.deepEqual([...back.told, ...gone.told], []);
  assert.equal(back.timers() + gone.timers(), 0);
});

test("a flood of output keeps one timer", () => {
  const { watch, timers } = started();
  for (let i = 0; i < 10_000; i++) watch.output();
  assert.equal(timers(), 1);
});

test("the screen drawn again for a view is the past until its last byte is drawn", () => {
  const writing = [];
  const feed = new Feed({
    write: (bytes, drawn) => writing.push(drawn),
    nextTask: (run) => run(),
    acknowledge: () => Promise.resolve(),
  });
  // The drawing in two slices, then output that came meanwhile.
  feed.push({ offset: null, bytes: new Uint8Array(SLICE_BYTES + 1) });
  feed.push({ offset: 0, bytes: new Uint8Array(1) });
  assert.equal(feed.replaying, true);
  writing.shift()();
  assert.equal(feed.replaying, true, "the drawing's second slice is still the past");
  assert.equal(writing.length, 1, "new output waits for the drawing");
  writing.shift()();
  assert.equal(feed.replaying, false, "what is written now is new");
});
