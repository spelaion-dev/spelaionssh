// What stands out in a session's output by the person's own rules (TERM-14, SSH-306): the
// matcher. `highlighter.ts` draws what it finds.
//
// A rule is a word or a pattern, and a pattern is whatever the person wrote: JavaScript's own
// regular expressions can take longer than anyone would wait on a short line (`(a+)+$`), and
// nothing can stop one once it runs. So the patterns are matched here. A pattern is compiled to a
// small program and every way through it is followed at once, one character at a time (Pike's
// machine): a line costs at most its length times the program's size, never more, and MAX_STEPS
// bounds that too. What it finds is what JavaScript finds, for the syntax it takes: characters,
// classes, groups, `|`, the repeats, `^ $ \b \B`; but for a repeat of something that may itself
// match nothing (`(a|b*?)*`), where JavaScript drops the empty rounds and may choose a longer
// match. Lookarounds, back references, `\p{…}` and flags are refused with a reason, never read
// as something else.
import type { HighlightRuleItem, ToneItem } from "./bindings";

/** The most a rule may cost on one line: beyond it, the rest of the line is left as it is. */
export const MAX_STEPS = 250_000;
/** The largest program a pattern may compile to. */
const MAX_PROGRAM = 2_000;
/** The most parts of a pattern compiled, counting each repeat of a part that compiles to nothing. */
const MAX_WORK = 20_000;

/** Why a pattern is not one it can match, and where: an index into its text. */
export type PatternProblem = {
  readonly kind:
    | "unclosedGroup"
    | "unopenedGroup"
    | "unclosedClass"
    | "nothingToRepeat"
    | "badRange"
    | "unsupported"
    | "tooLarge";
  readonly at: number;
};

class PatternError extends Error {
  readonly problem: PatternProblem;
  constructor(kind: PatternProblem["kind"], at: number) {
    super(kind);
    this.problem = { kind, at };
  }
}

// ---------------------------------------------------------------- characters

/** A set of UTF-16 code units: a table for ASCII, sorted ranges for all of it. */
type CharSet = { readonly ascii: Uint8Array; readonly ranges: readonly number[] };

/** The set of `pairs` (`from, to, from, to…`, in any order), or of everything else. */
function charSet(pairs: readonly number[], negated = false): CharSet {
  const sorted: [number, number][] = [];
  for (let i = 0; i < pairs.length; i += 2) sorted.push([pairs[i] ?? 0, pairs[i + 1] ?? 0]);
  sorted.sort((a, b) => a[0] - b[0]);
  const merged: [number, number][] = [];
  for (const [from, to] of sorted) {
    const last = merged[merged.length - 1];
    if (last && from <= last[1] + 1) last[1] = Math.max(last[1], to);
    else merged.push([from, to]);
  }
  let ranges = merged.flat();
  if (negated) {
    const others: number[] = [];
    let next = 0;
    for (const [from, to] of merged) {
      if (from > next) others.push(next, from - 1);
      next = to + 1;
    }
    if (next <= 0xffff) others.push(next, 0xffff);
    ranges = others;
  }
  const ascii = new Uint8Array(128);
  for (let i = 0; i < ranges.length; i += 2) {
    for (let c = ranges[i] ?? 0; c <= Math.min(ranges[i + 1] ?? 0, 127); c++) ascii[c] = 1;
  }
  return { ascii, ranges };
}

function has(set: CharSet, unit: number): boolean {
  if (unit < 128) return set.ascii[unit] === 1;
  const { ranges } = set;
  let low = 0;
  let high = ranges.length / 2 - 1;
  while (low <= high) {
    const middle = (low + high) >> 1;
    if (unit < (ranges[2 * middle] ?? 0)) high = middle - 1;
    else if (unit > (ranges[2 * middle + 1] ?? 0)) low = middle + 1;
    else return true;
  }
  return false;
}

const DIGITS = [48, 57];
const WORD = [48, 57, 65, 90, 95, 95, 97, 122];
const SPACES = [9, 13, 32, 32, 0xa0, 0xa0, 0x1680, 0x1680, 0x2000, 0x200a, 0x2028, 0x2029, 0x202f, 0x202f, 0x205f, 0x205f, 0x3000, 0x3000, 0xfeff, 0xfeff];
const LINE_ENDS = [10, 10, 13, 13, 0x2028, 0x2029];
const WORD_SET = charSet(WORD);

/** `\d`, `\w`, `\s` and what is not one, as pairs. */
function shorthand(letter: string): readonly number[] | null {
  switch (letter) {
    case "d":
      return DIGITS;
    case "w":
      return WORD;
    case "s":
      return SPACES;
    case "D":
      return charSet(DIGITS, true).ranges;
    case "W":
      return charSet(WORD, true).ranges;
    case "S":
      return charSet(SPACES, true).ranges;
    default:
      return null;
  }
}

// ---------------------------------------------------------------- parser

type Assertion = "start" | "end" | "boundary" | "notBoundary";
type Node =
  | { readonly kind: "set"; readonly set: CharSet }
  | { readonly kind: "assert"; readonly assertion: Assertion }
  | { readonly kind: "sequence"; readonly items: readonly Node[] }
  | { readonly kind: "either"; readonly options: readonly Node[] }
  | { readonly kind: "repeat"; readonly item: Node; readonly min: number; readonly max: number; readonly lazy: boolean };

class Parser {
  private at = 0;
  private readonly text: string;
  constructor(text: string) {
    this.text = text;
  }

  parse(): Node {
    const node = this.either();
    if (this.at < this.text.length) throw new PatternError("unopenedGroup", this.at);
    return node;
  }

  private either(): Node {
    const options = [this.sequence()];
    while (this.text[this.at] === "|") {
      this.at += 1;
      options.push(this.sequence());
    }
    return options.length === 1 && options[0] ? options[0] : { kind: "either", options };
  }

  private sequence(): Node {
    const items: Node[] = [];
    while (this.at < this.text.length && this.text[this.at] !== "|" && this.text[this.at] !== ")") {
      const item = this.atom();
      items.push(this.repeated(item));
    }
    return { kind: "sequence", items };
  }

  private atom(): Node {
    const at = this.at;
    const char = this.text[at] ?? "";
    switch (char) {
      case "(": {
        this.at += 1;
        if (this.text.startsWith("?:", this.at)) this.at += 2;
        else if (this.text[this.at] === "?") throw new PatternError("unsupported", at);
        const inside = this.either();
        if (this.text[this.at] !== ")") throw new PatternError("unclosedGroup", at);
        this.at += 1;
        return inside;
      }
      case "[":
        return { kind: "set", set: this.charClass() };
      case ".":
        this.at += 1;
        return { kind: "set", set: charSet(LINE_ENDS, true) };
      case "^":
        this.at += 1;
        return { kind: "assert", assertion: "start" };
      case "$":
        this.at += 1;
        return { kind: "assert", assertion: "end" };
      case "*":
      case "+":
      case "?":
        throw new PatternError("nothingToRepeat", at);
      case "{":
        // As JavaScript does: a brace that is no repeat is a brace.
        if (this.counts() !== null) throw new PatternError("nothingToRepeat", at);
        break;
      case "\\": {
        const letter = this.text[at + 1];
        if (letter === "b" || letter === "B") {
          this.at += 2;
          return { kind: "assert", assertion: letter === "b" ? "boundary" : "notBoundary" };
        }
        return { kind: "set", set: charSet(this.escape()) };
      }
      default:
        break;
    }
    this.at += 1;
    const unit = char.charCodeAt(0);
    return { kind: "set", set: charSet([unit, unit]) };
  }

  /** `item` with the repeat written after it, if there is one. */
  private repeated(item: Node): Node {
    const at = this.at;
    let min: number;
    let max: number;
    switch (this.text[at]) {
      case "*":
        [min, max] = [0, Infinity];
        this.at += 1;
        break;
      case "+":
        [min, max] = [1, Infinity];
        this.at += 1;
        break;
      case "?":
        [min, max] = [0, 1];
        this.at += 1;
        break;
      case "{": {
        const counts = this.counts();
        if (counts === null) return item;
        [min, max] = [counts.min, counts.max];
        this.at += counts.length;
        break;
      }
      default:
        return item;
    }
    if (item.kind === "assert") throw new PatternError("nothingToRepeat", at);
    if (max < min) throw new PatternError("badRange", at);
    if (min > MAX_PROGRAM || (max !== Infinity && max > MAX_PROGRAM)) throw new PatternError("tooLarge", at);
    const lazy = this.text[this.at] === "?";
    if (lazy) this.at += 1;
    return { kind: "repeat", item, min, max, lazy };
  }

  /** `{2}`, `{2,}` or `{2,5}` here; `null` when the brace is only a brace. */
  private counts(): { min: number; max: number; length: number } | null {
    const written = /^\{(\d+)(,(\d*))?\}/.exec(this.text.slice(this.at));
    if (written === null) return null;
    const min = Number(written[1]);
    const max = written[2] === undefined ? min : written[3] ? Number(written[3]) : Infinity;
    return { min, max, length: written[0].length };
  }

  /** The characters of the escape here, as pairs. */
  private escape(): readonly number[] {
    const at = this.at;
    const letter = this.text[at + 1] ?? "";
    const known = shorthand(letter);
    if (known !== null) {
      this.at += 2;
      return known;
    }
    const one = (unit: number, length: number) => {
      this.at += length;
      return [unit, unit];
    };
    switch (letter) {
      case "t":
        return one(9, 2);
      case "n":
        return one(10, 2);
      case "v":
        return one(11, 2);
      case "f":
        return one(12, 2);
      case "r":
        return one(13, 2);
      case "x":
      case "u": {
        const digits = this.text.slice(at + 2, at + (letter === "x" ? 4 : 6));
        if (!(letter === "x" ? /^[0-9a-f]{2}$/i : /^[0-9a-f]{4}$/i).test(digits)) throw new PatternError("unsupported", at);
        return one(parseInt(digits, 16), 2 + digits.length);
      }
      default:
        // A letter or a digit JavaScript gives a meaning, or none: never taken as itself.
        if (letter === "" || /[a-z0-9]/i.test(letter)) throw new PatternError("unsupported", at);
        return one(letter.charCodeAt(0), 2);
    }
  }

  /** `[…]`, whose `]` ends it wherever it is, as in JavaScript. */
  private charClass(): CharSet {
    const open = this.at;
    this.at += 1;
    const negated = this.text[this.at] === "^";
    if (negated) this.at += 1;
    const pairs: number[] = [];
    while (this.text[this.at] !== "]") {
      if (this.at >= this.text.length) throw new PatternError("unclosedClass", open);
      const at = this.at;
      const from = this.classItem();
      if (this.text[this.at] !== "-" || this.text[this.at + 1] === "]" || this.at + 1 >= this.text.length) {
        pairs.push(...from);
        continue;
      }
      this.at += 1;
      const to = this.classItem();
      const [low, lowEnd] = from;
      const [high, highEnd] = to;
      if (from.length !== 2 || to.length !== 2 || low !== lowEnd || high !== highEnd) {
        // `[\d-x]`: with a class at either end the dash is a dash.
        pairs.push(...from, 45, 45, ...to);
        continue;
      }
      if (low === undefined || high === undefined || high < low) throw new PatternError("badRange", at);
      pairs.push(low, high);
    }
    this.at += 1;
    return charSet(pairs, negated);
  }

  private classItem(): readonly number[] {
    if (this.text[this.at] === "\\") {
      if (this.text[this.at + 1] === "b") {
        this.at += 2;
        return [8, 8];
      }
      return this.escape();
    }
    const unit = this.text.charCodeAt(this.at);
    this.at += 1;
    return [unit, unit];
  }
}

// ---------------------------------------------------------------- program

const CHAR = 0;
const SPLIT = 1;
const JUMP = 2;
const ASSERT = 3;
const MATCH = 4;
const ASSERTIONS: readonly Assertion[] = ["start", "end", "boundary", "notBoundary"];

/** A compiled pattern: per instruction its operation and what it takes. A `SPLIT` tries `x`
 *  before `y`; the program ends in its only `MATCH`. */
type Program = {
  readonly op: Uint8Array;
  readonly x: Int32Array;
  readonly y: Int32Array;
  readonly sets: readonly CharSet[];
  /** The ASCII characters a match can begin with; `null` when it may match nothing at all. */
  readonly first: Uint8Array | null;
  /** The thread lists of a search, kept from one to the next. */
  readonly work: Work;
};

type Work = {
  now: Threads;
  next: Threads;
  /** The last position each instruction was reached at, as a number no search repeats. */
  readonly seen: Int32Array;
  stamp: number;
  readonly stack: Int32Array;
};
type Threads = { readonly pc: Int32Array; readonly start: Int32Array; count: number };

function mayBeEmpty(node: Node): boolean {
  switch (node.kind) {
    case "set":
      return false;
    case "assert":
      return true;
    case "sequence":
      return node.items.every(mayBeEmpty);
    case "either":
      return node.options.some(mayBeEmpty);
    case "repeat":
      return node.min === 0 || mayBeEmpty(node.item);
    default: {
      const unknown: never = node;
      return unknown;
    }
  }
}

function compile(node: Node): Program {
  const op: number[] = [];
  const x: number[] = [];
  const y: number[] = [];
  const sets: CharSet[] = [];
  let work = 0;
  const add = (operation: number, first = 0, second = 0): number => {
    if (op.length >= MAX_PROGRAM) throw new PatternError("tooLarge", 0);
    op.push(operation);
    x.push(first);
    y.push(second);
    return op.length - 1;
  };
  /** A split that goes in (to the next instruction) or out (set later), whichever is first. */
  const branch = (lazy: boolean) => {
    const at = add(SPLIT);
    return {
      at,
      out: (target: number) => {
        x[at] = lazy ? target : at + 1;
        y[at] = lazy ? at + 1 : target;
      },
    };
  };
  const emit = (part: Node): void => {
    work += 1;
    if (work > MAX_WORK) throw new PatternError("tooLarge", 0);
    switch (part.kind) {
      case "set":
        sets.push(part.set);
        add(CHAR, sets.length - 1);
        return;
      case "assert":
        add(ASSERT, ASSERTIONS.indexOf(part.assertion));
        return;
      case "sequence":
        part.items.forEach(emit);
        return;
      case "either": {
        const ends: number[] = [];
        part.options.forEach((option, index) => {
          if (index === part.options.length - 1) {
            emit(option);
            return;
          }
          const split = branch(false);
          emit(option);
          ends.push(add(JUMP));
          split.out(op.length);
        });
        for (const end of ends) x[end] = op.length;
        return;
      }
      case "repeat": {
        for (let n = 0; n < part.min; n++) emit(part.item);
        if (part.max === Infinity) {
          const split = branch(part.lazy);
          emit(part.item);
          add(JUMP, split.at);
          split.out(op.length);
          return;
        }
        const splits: { out: (target: number) => void }[] = [];
        for (let n = part.min; n < part.max; n++) {
          splits.push(branch(part.lazy));
          emit(part.item);
        }
        for (const split of splits) split.out(op.length);
        return;
      }
      default: {
        const unknown: never = part;
        return unknown;
      }
    }
  };
  emit(node);
  add(MATCH);
  const size = op.length;
  const threads = (): Threads => ({ pc: new Int32Array(size), start: new Int32Array(size), count: 0 });
  const program = { op: Uint8Array.from(op), x: Int32Array.from(x), y: Int32Array.from(y), sets };
  return {
    ...program,
    first: mayBeEmpty(node) ? null : firstOf(program),
    work: { now: threads(), next: threads(), seen: new Int32Array(size), stamp: 0, stack: new Int32Array(2 * size + 2) },
  };
}

/** The ASCII characters a match of `program` can begin with. */
function firstOf(program: Pick<Program, "op" | "x" | "y" | "sets">): Uint8Array {
  const first = new Uint8Array(128);
  const seen = new Uint8Array(program.op.length);
  const waiting = [0];
  for (let pc = waiting.pop(); pc !== undefined; pc = waiting.pop()) {
    if (seen[pc] === 1) continue;
    seen[pc] = 1;
    const x = program.x[pc] ?? 0;
    switch (program.op[pc]) {
      case CHAR:
        program.sets[x]?.ascii.forEach((is, unit) => {
          if (is === 1) first[unit] = 1;
        });
        break;
      case SPLIT:
        waiting.push(x, program.y[pc] ?? 0);
        break;
      case JUMP:
        waiting.push(x);
        break;
      case ASSERT:
        waiting.push(pc + 1);
        break;
      default:
        break;
    }
  }
  return first;
}

/** What a search has cost, against what it may. */
type Budget = { left: number };

function holds(assertion: Assertion, text: string, at: number): boolean {
  switch (assertion) {
    case "start":
      return at === 0;
    case "end":
      return at === text.length;
    case "boundary":
    case "notBoundary": {
      const before = at > 0 && has(WORD_SET, text.charCodeAt(at - 1));
      const after = at < text.length && has(WORD_SET, text.charCodeAt(at));
      return (before !== after) === (assertion === "boundary");
    }
    default: {
      const unknown: never = assertion;
      return unknown;
    }
  }
}

/** Puts in `list` every instruction that takes a character (or matches) reached from `from`
 *  without taking one, the preferred way first; one already there keeps its place. */
function follow(program: Program, list: Threads, from: number, start: number, text: string, at: number, budget: Budget): void {
  const { seen, stack, stamp } = program.work;
  let depth = 0;
  stack[depth++] = from;
  while (depth > 0) {
    const pc = stack[--depth] ?? 0;
    if (seen[pc] === stamp) continue;
    seen[pc] = stamp;
    budget.left -= 1;
    switch (program.op[pc]) {
      case JUMP:
        stack[depth++] = program.x[pc] ?? 0;
        break;
      case SPLIT:
        stack[depth++] = program.y[pc] ?? 0;
        stack[depth++] = program.x[pc] ?? 0;
        break;
      case ASSERT:
        if (holds(ASSERTIONS[program.x[pc] ?? 0] ?? "start", text, at)) stack[depth++] = pc + 1;
        break;
      default:
        list.pc[list.count] = pc;
        list.start[list.count] = start;
        list.count += 1;
    }
  }
}

/** The first match at `from` or after it, as JavaScript would choose it; `null` when there is
 *  none, or the budget ran out before it was known. */
function search(program: Program, text: string, from: number, budget: Budget): { start: number; end: number } | null {
  const { work, first } = program;
  let found: { start: number; end: number } | null = null;
  work.now.count = 0;
  work.stamp += 1;
  for (let at = from; at <= text.length; at++) {
    if (budget.left <= 0) return null;
    budget.left -= 1;
    const unit = at < text.length ? text.charCodeAt(at) : -1;
    if (found === null && (first === null || unit >= 128 || (unit >= 0 && first[unit] === 1))) {
      follow(program, work.now, 0, at, text, at, budget);
    }
    if (work.now.count === 0) {
      if (found !== null || unit === -1) return found;
      // Nothing under way: on to the next character, with nothing reached there yet.
      work.stamp += 1;
      continue;
    }
    const { now, next } = work;
    next.count = 0;
    work.stamp += 1;
    for (let i = 0; i < now.count; i++) {
      budget.left -= 1;
      const pc = now.pc[i] ?? 0;
      const start = now.start[i] ?? 0;
      if (program.op[pc] === MATCH) {
        // What comes after it in the list is less preferred, and what came before goes on.
        found = { start, end: at };
        break;
      }
      const set = program.sets[program.x[pc] ?? 0];
      if (unit >= 0 && set && has(set, unit)) follow(program, next, pc + 1, start, text, at + 1, budget);
    }
    work.now = next;
    work.next = now;
  }
  return found;
}

// ---------------------------------------------------------------- rules

/** Why `text` is not a pattern this can match; `null` when it is one. */
export function patternProblem(text: string): PatternProblem | null {
  try {
    compile(new Parser(text).parse());
    return null;
  } catch (error) {
    if (error instanceof PatternError) return error.problem;
    throw error;
  }
}

/** The rules a session uses, in the list's order: the ones `chosen` names (its files' list, by
 *  id), or the ones on when its files name none. */
export function rulesInUse(rules: readonly HighlightRuleItem[], chosen: readonly string[] | null): HighlightRuleItem[] {
  return rules.filter((rule) => (chosen === null ? rule.on : chosen.includes(rule.id)));
}

/** An id for a new rule that says `text`: what the files name it by, so it says what it is. */
export function ruleId(text: string, taken: readonly string[]): string {
  const base = text.toLowerCase().replace(/[^a-z0-9]+/g, "-").slice(0, 40).replace(/^-|-$/g, "") || "rule";
  let id = base;
  for (let n = 2; taken.includes(id); n++) id = `${base}-${n}`;
  return id;
}

/** A rule ready to be looked for. */
export type CompiledRule = { readonly tone: ToneItem } & (
  | { readonly kind: "word"; readonly text: string; readonly startsAsWord: boolean; readonly endsAsWord: boolean }
  | { readonly kind: "pattern"; readonly program: Program }
);

const LETTER = /[\p{L}\p{N}\p{M}_]/u;
const isLetter = (char: string | undefined) => char !== undefined && LETTER.test(char);

/** `text` in lower case with every character where it was. */
function lowered(text: string): string {
  const lower = text.toLowerCase();
  if (lower.length === text.length) return lower;
  return Array.from({ length: text.length }, (_, at) => {
    const one = text.charAt(at).toLowerCase();
    return one.length === 1 ? one : text.charAt(at);
  }).join("");
}

/** The rules as the matcher takes them. A pattern it cannot match is left out: Settings says
 *  why beside it. */
export function compileRules(rules: readonly HighlightRuleItem[]): CompiledRule[] {
  return rules.flatMap((rule): CompiledRule[] => {
    if (rule.text === "") return [];
    switch (rule.kind) {
      case "word":
        return [
          {
            kind: "word",
            tone: rule.tone,
            text: lowered(rule.text),
            startsAsWord: isLetter(rule.text.at(0)),
            endsAsWord: isLetter(rule.text.at(-1)),
          },
        ];
      case "pattern":
        try {
          return [{ kind: "pattern", tone: rule.tone, program: compile(new Parser(rule.text).parse()) }];
        } catch (error) {
          if (error instanceof PatternError) return [];
          throw error;
        }
      default: {
        const unknown: never = rule.kind;
        return unknown;
      }
    }
  });
}

/** A part of a line that stands out, by its place in the line's text. */
export type Run = { readonly start: number; readonly end: number; readonly tone: ToneItem };

/** The scan of one line, a rule a step: whoever draws stops between two when its time is up,
 *  and goes on later. */
export class LineScan {
  /** What the patterns have cost, for the tests. */
  steps = 0;
  private readonly rules: readonly CompiledRule[];
  private readonly text: string;
  /** Per character, the rule that marks it, from 1; the first of the list that does. */
  private readonly owner: Uint8Array;
  private next = 0;
  private lower: string | null = null;
  private result: readonly Run[] | null = null;

  constructor(rules: readonly CompiledRule[], text: string) {
    this.rules = rules;
    this.text = text;
    this.owner = new Uint8Array(text.length);
  }

  get done(): boolean {
    return this.next >= this.rules.length;
  }

  /** Looks for the next rule; whether it was the last. */
  step(): boolean {
    const rule = this.rules[this.next];
    if (rule === undefined) return true;
    this.next += 1;
    switch (rule.kind) {
      case "word":
        this.word(rule);
        break;
      case "pattern":
        this.pattern(rule.program);
        break;
      default: {
        const unknown: never = rule;
        return unknown;
      }
    }
    return this.done;
  }

  /** What stands out, once every rule was looked for: in order, two of a tone side by side as
   *  one. */
  get runs(): readonly Run[] {
    if (this.result !== null) return this.result;
    const runs: { start: number; end: number; tone: ToneItem }[] = [];
    for (let at = 0; at < this.owner.length; at++) {
      const tone = this.rules[(this.owner[at] ?? 0) - 1]?.tone;
      if (tone === undefined) continue;
      const last = runs[runs.length - 1];
      if (last && last.end === at && last.tone === tone) last.end = at + 1;
      else runs.push({ start: at, end: at + 1, tone });
    }
    if (this.done) this.result = runs;
    return runs;
  }

  private mark(start: number, end: number): void {
    for (let at = start; at < end; at++) if (this.owner[at] === 0) this.owner[at] = this.next;
  }

  private word(rule: Extract<CompiledRule, { kind: "word" }>): void {
    this.lower ??= lowered(this.text);
    for (let at = this.lower.indexOf(rule.text); at !== -1; ) {
      const end = at + rule.text.length;
      const whole = !(rule.startsAsWord && isLetter(this.text[at - 1])) && !(rule.endsAsWord && isLetter(this.text[end]));
      if (whole) this.mark(at, end);
      at = this.lower.indexOf(rule.text, whole ? end : at + 1);
    }
  }

  private pattern(program: Program): void {
    const budget = { left: MAX_STEPS };
    for (let at = 0; at <= this.text.length; ) {
      const found = search(program, this.text, at, budget);
      if (found === null) break;
      this.mark(found.start, found.end);
      // A match of nothing marks nothing: the search goes on after it.
      at = found.end > found.start ? found.end : found.end + 1;
    }
    this.steps += MAX_STEPS - budget.left;
  }
}
