// Choosing which of the smoke test's steps run (SSH-194): --list, --from, --only and --skip, as
// SpelaionDB's Windows smoke has them. smoke/run.mjs keeps its steps in one list, each
// `{ name, needs, run }`; this file reads the command line and decides which of them run. It
// starts nothing and touches no file, so `--list` changes nothing.
//
// - With no flag every step runs, in order: CI runs it that way.
// - A step that starts from what an earlier one leaves (a saved connection, a trusted key, an
//   open session, a trusted team folder) names that step in `needs`, by its whole name. A
//   selected step brings the steps it needs, and theirs, and the run says why each came. A step
//   brought that way runs as it does in a full run, with all its checks: that is how a step run
//   alone gets the app's state it starts from.
// - The steps always run in the list's order.

const USAGE = `Usage: node smoke/run.mjs [--list] [--from <step>] [--only <step>]... [--skip <step>]...
  --list           print every step with its number and exit (the app is not started); with
                   --from, --only or --skip, print what would run and exit
  --from <step>    start at that step and run every step after it
  --only <step>    run only that step (repeat it for more); with --from, both are run
  --skip <step>    leave that step out (repeat it for more)
<step> is a step's number, a case-insensitive part of its name, or a /regular expression/.
A step's needs are run with it.`;

/** A usage or selection error: smoke/run.mjs prints it and exits with 2. */
export class StepError extends Error {}

/** The command line's step flags. */
export function parseStepArguments(args) {
  const selection = { list: false, help: false, from: undefined, only: [], skip: [] };
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    const value = () => {
      const next = args[++i];
      if (next === undefined || next.startsWith("--")) throw new StepError(`${arg} needs a step\n\n${USAGE}`);
      return next;
    };
    if (arg === "--list") selection.list = true;
    else if (arg === "--from") {
      if (selection.from !== undefined) throw new StepError(`--from is given twice\n\n${USAGE}`);
      selection.from = value();
    } else if (arg === "--only") selection.only.push(value());
    else if (arg === "--skip") selection.skip.push(value());
    else if (arg === "--help" || arg === "-h") selection.help = true;
    else throw new StepError(`unknown argument ${arg}\n\n${USAGE}`);
  }
  selection.active = selection.from !== undefined || selection.only.length > 0 || selection.skip.length > 0;
  return selection;
}

export const usage = () => USAGE;

/** The steps numbered from 1, each `needs` turned into the step it names. A need that names no
 *  earlier step is the smoke test's own mistake, found before anything starts. */
export function numberSteps(list) {
  const steps = list.map((step, i) => ({ ...step, index: i + 1, needs: step.needs ?? [] }));
  const seen = new Set();
  for (const step of steps) {
    if (seen.has(step.name)) throw new StepError(`two steps are named "${step.name}"`);
    seen.add(step.name);
  }
  for (const step of steps) {
    step.needed = step.needs.map((name) => {
      const found = steps.find((other) => other.name === name);
      if (!found) throw new StepError(`step #${step.index} "${step.name}" needs "${name}", which is no step's name`);
      if (found.index >= step.index) throw new StepError(`step #${step.index} "${step.name}" needs "${name}", which is not an earlier step`);
      return found;
    });
  }
  return steps;
}

function matcher(pattern) {
  if (/^\d+$/.test(pattern)) {
    const number = Number(pattern);
    return (step) => step.index === number;
  }
  const regex = /^\/(.+)\/([a-z]*)$/.exec(pattern);
  if (regex) {
    let re;
    try {
      re = new RegExp(regex[1], regex[2].includes("i") ? regex[2] : `${regex[2]}i`);
    } catch (error) {
      throw new StepError(`${pattern} is not a regular expression: ${error.message}`);
    }
    return (step) => re.test(step.name);
  }
  const lower = pattern.toLowerCase();
  return (step) => step.name.toLowerCase().includes(lower);
}

const describe = (step) => `#${step.index} "${step.name}"`;

/** Every step, for an error about a name that matched none. */
function allNames(steps) {
  return steps.map((step) => `  ${String(step.index).padStart(3)}  ${step.name}`).join("\n");
}

function resolve(steps, pattern, flag) {
  const matched = steps.filter(matcher(pattern));
  if (!matched.length) throw new StepError(`${flag} "${pattern}" matches no step. The steps are:\n${allNames(steps)}`);
  return matched;
}

/** Which steps run (in order), and why the ones nobody named do. */
export function selectSteps(steps, selection) {
  const chosen = new Set();
  if (selection.from === undefined && !selection.only.length) steps.forEach((step) => chosen.add(step));
  if (selection.from !== undefined) {
    const matched = resolve(steps, selection.from, "--from");
    if (matched.length > 1) {
      throw new StepError(`--from "${selection.from}" matches ${matched.length} steps; give more of the name, or its number:\n${matched.map((step) => `  ${describe(step)}`).join("\n")}`);
    }
    steps.filter((step) => step.index >= matched[0].index).forEach((step) => chosen.add(step));
  }
  for (const pattern of selection.only) resolve(steps, pattern, "--only").forEach((step) => chosen.add(step));
  const skipped = new Set();
  for (const pattern of selection.skip) for (const step of resolve(steps, pattern, "--skip")) skipped.add(step);
  for (const step of skipped) chosen.delete(step);

  const reasons = new Map();
  const pending = [...chosen];
  const run = new Set(pending);
  while (pending.length) {
    const step = pending.pop();
    for (const needed of step.needed) {
      if (skipped.has(needed)) throw new StepError(`${describe(step)} needs ${describe(needed)}, which --skip leaves out`);
      if (run.has(needed)) continue;
      run.add(needed);
      reasons.set(needed, `needed by ${describe(step)}`);
      pending.push(needed);
    }
  }
  return { run: steps.filter((step) => run.has(step)), reasons, skipped };
}

/** `--list` with no selection: every step, with what it needs. */
export function listText(steps) {
  return steps
    .map((step) => `${String(step.index).padStart(3)}  ${step.name}${step.needed.length ? `  [needs ${step.needed.map((needed) => `#${needed.index}`).join(", ")}]` : ""}`)
    .join("\n");
}

/** What a selection runs, and why. */
export function planText(steps, { run, reasons, skipped }, heading) {
  const named = run.filter((step) => !reasons.has(step));
  const added = run.filter((step) => reasons.has(step));
  const lines = [`${heading}: ${run.length} of ${steps.length} steps run, ${steps.length - run.length} left out${skipped.size ? ` (${skipped.size} by --skip)` : ""}.`];
  const shown = named.length > 20 ? [...named.slice(0, 3), null, ...named.slice(-3)] : named;
  lines.push("  selected:");
  for (const step of shown) lines.push(step ? `    ${describe(step)}` : `    ... ${named.length - 6} more`);
  if (added.length) {
    lines.push("  run as well:");
    for (const step of added) lines.push(`    ${describe(step)}: ${reasons.get(step)}`);
  }
  if (skipped.size) {
    lines.push("  skipped by --skip:");
    for (const step of steps.filter((s) => skipped.has(s))) lines.push(`    ${describe(step)}`);
  }
  return lines.join("\n");
}
