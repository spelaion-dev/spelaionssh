// Drawing what stands out in a session's output (src/highlighter.ts, TERM-14, SSH-306), on
// xterm.js itself, without a window: only how the text looks changes, a program's own colors are
// kept, full-screen programs are left alone, and a slow pattern takes a slice of each frame.
import assert from "node:assert/strict";
import { test } from "node:test";
import xterm from "@xterm/xterm";
import { LineScan } from "../src/highlight.ts";
import { Highlighter } from "../src/highlighter.ts";

const COLORS = Object.fromEntries(
  ["neutral", "green", "blue", "amber", "red"].map((tone, n) => [tone, { background: `#00000${n}`, foreground: `#10000${n}` }]),
);
const TONES = Object.fromEntries(Object.entries(COLORS).map(([tone, color]) => [color.background, tone]));
const rule = (text, tone = "red", kind = "word") => ({ id: text, text, kind, tone, on: true });

/** A terminal with a highlighter whose frames come when told to, on a clock that each look at it
 *  moves by `tick` milliseconds. */
function harness({ cols = 40, rows = 6, scrollback = 100, rules = [rule("ERROR")], tick = 0 } = {}) {
  const term = new xterm.Terminal({ cols, rows, scrollback, allowProposedApi: true });
  const frames = [];
  let now = 0;
  const highlighter = new Highlighter(term, {
    now: () => (now += tick),
    frame: (run) => {
      frames.push(run);
      return () => void frames.splice(frames.indexOf(run), 1);
    },
  });
  highlighter.setColors(COLORS);
  highlighter.setRules(rules);
  highlighter.setVisible(true);
  const runFrame = () => frames.splice(0).forEach((run) => run());
  runFrame();
  return {
    term,
    highlighter,
    frames,
    runFrame,
    /** Time goes by with nothing done. */
    advance: (ms) => void (now += ms),
    now: () => now,
    write: (text) => new Promise((done) => term.write(text, () => setTimeout(done))),
    /** What stands out: `line: text tone`, as the buffer has it. */
    marked: () =>
      [...term._core._decorationService.decorations]
        .filter((one) => !one.marker.isDisposed)
        .map(({ marker, options }) => {
          const line = term.buffer.normal.getLine(marker.line);
          assert.equal(options.layer, "bottom");
          assert.equal(options.foregroundColor, COLORS[TONES[options.backgroundColor]].foreground);
          return `${marker.line}: ${line.translateToString(false, options.x, options.x + options.width)} ${TONES[options.backgroundColor]}`;
        })
        .sort(),
  };
}

test("what matches stands out as soon as it is written, and the text stays as it was", async () => {
  const at = harness({ rules: [rule("ERROR"), rule("disk \\w+", "blue", "pattern")] });
  await at.write("ok\r\nan ERROR on disk sda\r\n");
  assert.deepEqual(at.marked(), ["1: ERROR red", "1: disk sda blue"]);
  assert.equal(at.term.buffer.active.getLine(1).translateToString(true), "an ERROR on disk sda");
  assert.equal(at.term.buffer.active.getLine(1).getCell(3).isFgDefault(), true);
});

test("with no rules nothing is drawn, and nothing waits for a frame", async () => {
  const at = harness({ rules: [] });
  await at.write("ERROR\r\n".repeat(20));
  assert.deepEqual(at.marked(), []);
  assert.equal(at.frames.length, 0);
});

test("a program's own colors are kept", async () => {
  const at = harness();
  await at.write("\x1b[31mERROR\x1b[0m \x1b[42mERROR\x1b[0m \x1b[7mERROR\x1b[0m \x1b[8mERROR\x1b[0m \x1b[1mERROR\x1b[0m\r\n");
  // Only the bold one has the terminal's own colors.
  assert.deepEqual(at.marked(), ["0: ERROR red"]);
  at.runFrame();
  await at.write("ER\x1b[31mROR\x1b[0m\r\n");
  assert.deepEqual(at.marked(), ["0: ERROR red", "1: ER red"]);
});

test("a full-screen program is left alone, and the output is marked again after it", async () => {
  const at = harness();
  await at.write("ERROR\r\n");
  await at.write("\x1b[?1049h\x1b[HERROR");
  at.runFrame();
  assert.deepEqual(at.marked(), []);
  await at.write("\x1b[?1049l");
  at.runFrame();
  assert.deepEqual(at.marked(), ["0: ERROR red"]);
});

test("a match that goes on in the next row is marked in both, and wide characters keep their cells", async () => {
  const at = harness({ cols: 10, rules: [rule("ERROR"), rule("名前", "blue")] });
  await at.write("1234567 ERROR\r\n");
  assert.deepEqual(at.marked(), ["0: ER red", "1: ROR red"]);
  const wide = harness({ rules: [rule("ERROR"), rule("名前", "blue"), rule("e\u0301a", "green")] });
  await wide.write("漢字 ERROR (名前) e\u0301a ERROR\r\n");
  assert.deepEqual(wide.marked(), ["0: ERROR red", "0: ERROR red", "0: e\u0301a green", "0: 名前 blue"]);
});

test("a line written over is marked as it is now", async () => {
  const at = harness();
  await at.write("ERROR 1");
  assert.deepEqual(at.marked(), ["0: ERROR red"]);
  at.runFrame();
  await at.write("\r\x1b[Kfine");
  assert.deepEqual(at.marked(), []);
  at.runFrame();
  await at.write("\r\x1b[Kan ERROR");
  assert.deepEqual(at.marked(), ["0: ERROR red"]);
});

test("only the rows in view and a few beyond are marked, wherever the person scrolls", async () => {
  const at = harness({ rows: 5, scrollback: 200 });
  await at.write("ERROR\r\n".repeat(100));
  at.runFrame();
  const shown = () => at.marked().map((line) => Number(line.split(":")[0]));
  assert.ok(shown().length <= 15, `${shown().length} rows`);
  assert.ok(shown().includes(99));
  at.term.scrollToTop();
  at.runFrame();
  assert.ok(shown().includes(0) && !shown().includes(99));
});

test("the marks go with their lines as the scrollback fills, and none is left behind", async () => {
  const at = harness({ rows: 5, scrollback: 10 });
  for (let n = 0; n < 60; n++) {
    await at.write(n % 7 === 0 ? `${n} ERROR\r\n` : `${n} fine\r\n`);
    at.runFrame();
    for (const line of at.marked()) assert.match(line, /ERROR/);
  }
  assert.ok(at.term.markers.length <= 15, `${at.term.markers.length} markers`);
});

test("the rules, the colors and the size change at once what is on screen", async () => {
  const at = harness();
  await at.write("ERROR and WARN\r\n");
  at.highlighter.setRules([rule("WARN", "amber")]);
  at.runFrame();
  assert.deepEqual(at.marked(), ["0: WARN amber"]);
  at.highlighter.setColors({ ...COLORS, amber: COLORS.blue });
  at.runFrame();
  assert.deepEqual(at.marked(), ["0: WARN blue"]);
  at.highlighter.setColors(COLORS);
  at.term.resize(12, 6);
  at.runFrame();
  assert.deepEqual(at.marked(), ["0: WA amber", "1: RN amber"]);
  at.highlighter.setRules([]);
  assert.deepEqual(at.marked(), []);
});

test("a hidden terminal is not looked at, and is marked when it is back", async () => {
  const at = harness();
  await at.write("ERROR\r\n");
  at.highlighter.setVisible(false);
  assert.deepEqual(at.marked(), []);
  await at.write("ERROR\r\n");
  assert.equal(at.frames.length, 0);
  assert.deepEqual(at.marked(), []);
  at.highlighter.setVisible(true);
  assert.deepEqual(at.marked(), ["0: ERROR red", "1: ERROR red"]);
  at.highlighter.dispose();
  assert.deepEqual(at.marked(), []);
  assert.equal(at.frames.length, 0);
});

test("a flood is looked at once a frame, not once a write", async () => {
  const at = harness();
  let looks = 0;
  const original = at.term.registerMarker.bind(at.term);
  at.term.registerMarker = (offset) => {
    looks += 1;
    return original(offset);
  };
  for (let n = 0; n < 30; n++) await at.write(`${n} ERROR\r\n`);
  assert.ok(looks <= 1, `${looks} marks before a frame came`);
  at.runFrame();
  assert.ok(at.marked().length >= 5);
});

test("in a flood, looking for matches takes at most a twentieth of the time, and at its end all is marked", async () => {
  // Every look at the clock is half a millisecond later, so a screen takes more than a frame's
  // budget; the screen is drawn every 6 ms.
  const at = harness({ rows: 20, tick: 0.5 });
  let looking = 0;
  const timed = async (run) => {
    const before = at.now();
    await run();
    const took = at.now() - before;
    // Asking only whether it may look is not looking.
    if (took > 1) looking += took;
  };
  const start = at.now();
  for (let n = 0; n < 100; n++) {
    // Each line its own, as a log's.
    const lines = Array.from({ length: 20 }, (_, line) => `${n}.${line} ERROR\r\n`).join("");
    await timed(() => at.write(lines));
    at.advance(6);
    await timed(() => at.runFrame());
  }
  const share = looking / (at.now() - start);
  // A little over a twentieth: this clock moves each time it is asked, also where no time goes by.
  assert.ok(share > 0 && share < 0.08, `looking took ${(share * 100).toFixed(0)} % of the time`);
  for (let n = 0; n < 150; n++) {
    at.advance(6);
    at.runFrame();
  }
  const buffer = at.term.buffer.active;
  const inView = at.marked().filter((mark) => Number(mark.split(":")[0]) >= buffer.viewportY);
  assert.equal(inView.length, 19);
  assert.equal(at.frames.length, 0);
});

test("when the time of a frame is up, the rest waits for the next ones", async () => {
  // Every look at the clock is 3 ms later: a frame has room for a rule or two.
  const rules = Array.from({ length: 10 }, (_, n) => rule(`w${n}`));
  const at = harness({ rules, tick: 3 });
  await at.write("w0 w9\r\nw5\r\n");
  assert.deepEqual(at.marked(), []);
  let frames = 0;
  while (at.frames.length > 0 && frames < 200) {
    // Long enough for it to have rested.
    at.advance(200);
    at.runFrame();
    frames += 1;
  }
  assert.ok(frames > 5 && frames < 200, `${frames} frames`);
  assert.deepEqual(at.marked(), ["0: w0 red", "0: w9 red", "1: w5 red"]);
});

test("a slow pattern never holds a frame, however much there is to look at", async (t) => {
  // Counted in the matcher's steps, never timed: a busy machine stops this process for longer than
  // any frame may take, whatever it was doing. The clock goes by the steps, a millisecond for each
  // 50,000: slower than the matcher is once warm, so a frame has time for 200,000 and one rule more.
  const STEPS_PER_MS = 50_000;
  const rules = [rule("(a+)+$", "red", "pattern"), rule("((a{0,9}){0,9}){0,9}b", "blue", "pattern"), rule("(.*)(.*)(.*)=", "green", "pattern")];
  const at = harness({ cols: 200, rows: 60, scrollback: 1000, rules });
  let steps = 0;
  const { step } = LineScan.prototype;
  t.after(() => void (LineScan.prototype.step = step));
  LineScan.prototype.step = function () {
    const before = this.steps;
    const last = step.call(this);
    steps += this.steps - before;
    at.advance((this.steps - before) / STEPS_PER_MS);
    return last;
  };
  const frames = [];
  const frame = async (run) => {
    steps = 0;
    await run();
    frames.push(steps);
  };
  // Each line its own: what is known of a line is kept by its text.
  const lines = Array.from({ length: 60 }, (_, n) => `${"a".repeat(390)}!${n}\r\n`).join("");
  await frame(() => at.write(lines));
  while (at.frames.length > 0 && frames.length < 1000) {
    // Long enough for it to have rested: each frame is one that looks.
    at.advance(1000);
    await frame(() => at.runFrame());
  }
  assert.equal(at.frames.length, 0, "it never ends");
  // A number of its own, not MAX_STEPS: a larger limit has to be seen here. It is some 10 ms of a
  // matcher just started, and PERF-6 allows 100 without drawing.
  const longest = Math.max(...frames);
  assert.ok(longest <= 500_000, `a frame took ${longest} steps`);
  // All of it is many frames' worth, so it was the limits that kept each one short.
  const all = frames.reduce((sum, one) => sum + one, 0);
  assert.ok(all > 10 * 500_000, `only ${all} steps in all`);
});
