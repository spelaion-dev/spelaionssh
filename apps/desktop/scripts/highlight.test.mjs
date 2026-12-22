// What stands out in a session's output (src/highlight.ts, TERM-14, SSH-306): the matcher finds
// what JavaScript's own regular expressions find, and its work never grows with the pattern's
// shape as theirs does.
import assert from "node:assert/strict";
import { test } from "node:test";
import { LineScan, MAX_STEPS, compileRules, patternProblem, ruleId, rulesInUse } from "../src/highlight.ts";

const rule = (text, kind = "word", tone = "red", id = text) => ({ id, text, kind, tone, on: true });
const pattern = (text, tone) => rule(text, "pattern", tone);

/** The parts of `text` that stand out, each with its tone. */
function found(rules, text) {
  const scan = new LineScan(compileRules(rules), text);
  while (!scan.step());
  return scan.runs.map((run) => [text.slice(run.start, run.end), run.tone]);
}
const texts = (rules, text) => found(rules, text).map(([part]) => part);

test("a word is found whole, in upper or lower case", () => {
  assert.deepEqual(texts([rule("ERROR")], "ERROR error Error: errors _error noerror error"), ["ERROR", "error", "Error", "error"]);
  assert.deepEqual(texts([rule("año")], "AÑO años año"), ["AÑO", "año"]);
  assert.deepEqual(texts([rule("out of memory")], "Out of memory"), ["Out of memory"]);
  // A text that does not begin or end as a word has no word to be whole there.
  assert.deepEqual(texts([rule("[x]")], "a[x]b"), ["[x]"]);
  assert.deepEqual(texts([rule("a.b")], "axb a.b"), ["a.b"]);
  // A letter whose lower case is longer than itself moves nothing after it.
  assert.deepEqual(texts([rule("error")], "İİ ERROR"), ["ERROR"]);
});

test("a pattern matches its case as written, and what matches nothing marks nothing", () => {
  assert.deepEqual(texts([pattern("E[A-Z]+")], "ERROR error EX"), ["ERROR", "EX"]);
  assert.deepEqual(texts([pattern("x*")], "aabxxb"), ["xx"]);
  assert.deepEqual(texts([pattern("^")], "aab"), []);
});

test("the first rule of the list wins where two meet", () => {
  const rules = [rule("WARN", "word", "amber"), pattern(".+", "blue"), rule("disk", "word", "red")];
  assert.deepEqual(found(rules, "a WARN disk"), [["a ", "blue"], ["WARN", "amber"], [" disk", "blue"]]);
});

test("a pattern it cannot match is said with where, and marks nothing", () => {
  for (const [text, kind, at] of [
    ["(a", "unclosedGroup", 0],
    ["a)", "unopenedGroup", 1],
    ["[a", "unclosedClass", 0],
    ["*a", "nothingToRepeat", 0],
    ["a**", "nothingToRepeat", 2],
    ["a|+", "nothingToRepeat", 2],
    ["^*", "nothingToRepeat", 1],
    ["a{3,2}", "badRange", 1],
    ["[z-a]", "badRange", 1],
    ["a\\", "unsupported", 1],
    ["(a)\\1", "unsupported", 3],
    ["(?=a)", "unsupported", 0],
    ["(?<!a)b", "unsupported", 0],
    ["(?i)a", "unsupported", 0],
    ["\\p{L}", "unsupported", 0],
    ["\\q", "unsupported", 0],
    ["(a{500}){500}", "tooLarge", 0],
    ["((((){1000}){1000}){1000}){1000}", "tooLarge", 0],
    ["a{99999999}", "tooLarge", 0],
  ]) {
    const problem = patternProblem(text);
    assert.equal(problem?.kind, kind, text);
    if (kind !== "tooLarge") assert.equal(problem.at, at, text);
    assert.deepEqual(texts([pattern(text), rule("b")], "a b"), ["b"], text);
  }
  for (const text of ["a{", "a{,3}", "]", "a{2}", "[]a]", "[^]", "\\/", "\\-", "(?:a|)b"]) assert.equal(patternProblem(text), null, text);
});

/** Pseudo-random, and the same on every run. */
function random(seed) {
  let state = seed;
  return (n) => {
    state = (Math.imul(state, 1103515245) + 12345) & 0x7fffffff;
    return (state >> 8) % n;
  };
}

test("it finds what JavaScript's regular expressions find", () => {
  const next = random(306);
  const atoms = ["a", "b", "c", ".", "\\w", "\\d", "\\s", "\\W", "[ab]", "[^a]", "[a-c1]", "\\b", "\\B", "^", "$", "1", " ", "[\\d-]"];
  const repeats = ["", "", "", "*", "+", "?", "*?", "+?", "??", "{2}", "{1,2}", "{0,2}?", "{1,}"];
  const anchors = new Set(["\\b", "\\B", "^", "$"]);
  // Whether each part may match nothing is kept: a repeat of such a part is where JavaScript has
  // a rule of its own (it drops a round that matched nothing), which the matcher does not copy.
  const build = (depth) => {
    const count = 1 + next(3);
    let source = "";
    let empty = true;
    for (let i = 0; i < count; i++) {
      let part = "";
      let partEmpty = false;
      if (depth > 0 && next(3) === 0) {
        const options = [build(depth - 1)];
        if (next(2) === 0) options.push(next(6) === 0 ? { source: "", empty: true } : build(depth - 1));
        part = `${next(2) === 0 ? "(" : "(?:"}${options.map((option) => option.source).join("|")})`;
        partEmpty = options.some((option) => option.empty);
      } else {
        part = atoms[next(atoms.length)];
        partEmpty = anchors.has(part);
      }
      const repeat = partEmpty ? "" : repeats[next(repeats.length)];
      source += part + repeat;
      if (!partEmpty && !/^([*?]|\{0)/.test(repeat)) empty = false;
    }
    return { source, empty };
  };
  let marked = 0;
  for (let i = 0; i < 6000; i++) {
    const { source } = build(3);
    const length = next(14);
    let text = "";
    for (let n = 0; n < length; n++) text += "aabbc1 -"[next(8)];
    assert.equal(patternProblem(source), null, source);
    const owner = new Array(text.length).fill(false);
    for (const match of text.matchAll(new RegExp(source, "g"))) owner.fill(true, match.index, match.index + match[0].length);
    const mine = new Array(text.length).fill(false);
    const scan = new LineScan(compileRules([pattern(source)]), text);
    while (!scan.step());
    for (const run of scan.runs) mine.fill(true, run.start, run.end);
    assert.deepEqual(mine, owner, `/${source}/ on ${JSON.stringify(text)}`);
    if (owner.some(Boolean)) marked += 1;
  }
  assert.ok(marked > 2000, `only ${marked} matched something`);
});

test("escapes and classes mean what JavaScript's do", () => {
  for (const source of ["\\x41+", "\\u0042", "[\\x41-\\x43]", "\\t", "[\\]]", "[a\\-z]", "\\.", "[.]", "[^\\w\\s]", "[\\b]", "[\\D]", "\\S+", "a{,3}", "a{", "]", "\\$\\{", "ñ+", "[à-ü]", "😀", "[^a]"]) {
    for (const text of ["ABC a-z ]]", "a{,3} a{", "\t.\b${", "ñañ ü 😀", "\u00a0 \u2028x"]) {
      const expected = [...text.matchAll(new RegExp(source, "g"))].map((match) => match[0]).join("");
      assert.equal(texts([pattern(source)], text).join(""), expected, `/${source}/ on ${JSON.stringify(text)}`);
    }
  }
});

test("a pattern made to be slow costs a bounded number of steps, whatever the line", () => {
  // Each takes JavaScript's own engine longer than anyone would wait: 2^n steps, or n^3 and more.
  const slow = ["(a+)+$", "(a|aa)+$", "(a*)*b", "(a|a)*b", "a*a*a*a*a*a*b", "(.*)(.*)(.*)(.*)=", "(a?){40}a{40}", "((a{0,9}){0,9}){0,9}b"];
  const line = `${"a".repeat(20_000)}!`;
  for (const source of slow) {
    assert.equal(patternProblem(source), null, source);
    const scan = new LineScan(compileRules([pattern(source)]), line);
    while (!scan.step());
    assert.ok(scan.steps <= MAX_STEPS + 5_000, `/${source}/ took ${scan.steps} steps`);
  }
  // A repeat of what may match nothing ends, and matches what it would.
  assert.deepEqual(texts([pattern("(a*)*b")], "xaab ab"), ["aab", "ab"]);
  // On a line of a usual length the bound is never reached, and it is matched right.
  assert.deepEqual(texts([pattern("(a+)+$")], `${"a".repeat(200)}!`), []);
  assert.deepEqual(texts([pattern("(a+)+$")], "a".repeat(200)), ["a".repeat(200)]);
});

test("a line is scanned one rule a step, so whoever draws can stop between two", () => {
  const scan = new LineScan(compileRules([rule("a"), rule("b"), rule("c")]), "a b c");
  assert.equal(scan.step(), false);
  assert.equal(scan.step(), false);
  assert.equal(scan.step(), true);
  assert.equal(scan.runs.length, 3);
});

test("a session uses the rules its files name, in the list's order, else the ones on", () => {
  const rules = [rule("one"), { ...rule("two"), on: false }, rule("three")];
  const ids = (chosen) => rulesInUse(rules, chosen).map((used) => used.id);
  assert.deepEqual(ids(null), ["one", "three"]);
  assert.deepEqual(ids([]), []);
  // One named is used though it is off in the settings; one there is not is left.
  assert.deepEqual(ids(["three", "two", "gone"]), ["two", "three"]);
});

test("a new rule's id is its text in the form the files take, and no other rule's", () => {
  assert.equal(ruleId("ERROR", []), "error");
  assert.equal(ruleId("out of memory", ["error"]), "out-of-memory");
  assert.equal(ruleId("ERROR", ["error", "error-2"]), "error-3");
  assert.equal(ruleId("\\d+ ms", []), "d-ms");
  assert.equal(ruleId("…", []), "rule");
  assert.match(ruleId("x".repeat(200), []), /^x{1,40}$/);
});
