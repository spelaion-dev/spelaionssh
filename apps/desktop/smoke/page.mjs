// What the smoke test does in the page (SSH-26), on top of a driver (`drivers.mjs`): find
// things the way a person does (a button by its text, a field by its label, a tree row by its
// name), and wait for what the app shows. Every wait has a deadline and says what it waited
// for when it fails.
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { A11Y_PROBLEMS } from "./a11y.mjs";

const WAIT_MS = 30_000;
const js = (value) => JSON.stringify(value);

export class Page {
  constructor(driver, log, artifacts) {
    this.driver = driver;
    this.log = log;
    this.artifacts = artifacts;
    this.marks = 0;
  }

  /** Waits until `expression` is truthy, and returns its value. */
  async waitFor(what, expression, ms = WAIT_MS) {
    const deadline = Date.now() + ms;
    let last;
    while (Date.now() < deadline) {
      try {
        const value = await this.driver.evaluate(`(${expression}) || null`);
        if (value) return value;
      } catch (error) {
        last = error;
      }
      await sleep(200);
    }
    throw new Error(`timed out waiting for ${what}${last ? ` (${last.message})` : ""}`);
  }

  /** Does `action` (a function of the element, as text) to the element `finder` (an expression)
   *  finds, waiting for it to be there. Both in one call: between two, the page can draw the
   *  element again as another one (a list read again), and the one found is gone (SSH-348).
   *  It is looked for once at least, however little `ms` is. Only finding it is tried again:
   *  `action` runs once, and a failure of it, or of a call, which may have run it, is the step's. */
  async act(what, finder, action, ms = WAIT_MS) {
    const deadline = Date.now() + ms;
    let last;
    do {
      const now = await this.driver.evaluate(
        `(() => { let e;
                  try { e = ${finder}; } catch (error) { return { looking: String(error) }; }
                  if (!e) return {};
                  try { (${action})(e); } catch (error) { return { failed: String(error) }; }
                  return { done: true }; })()`,
      );
      if (now.done) return;
      if (now.failed) throw new Error(`${what}: ${now.failed}`);
      last = now.looking;
      await sleep(200);
    } while (Date.now() < deadline);
    throw new Error(`timed out waiting for ${what}${last ? ` (${last})` : ""}`);
  }

  /** Opens the context menu of the element `finder` finds, as a right click does. */
  openMenu(what, finder) {
    return this.act(
      what,
      finder,
      `(e) => { const b = e.getBoundingClientRect();
                e.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, clientX: b.left + 10, clientY: b.top + 5 })); }`,
    );
  }

  /** Marks the element `finder` (an expression) finds, and returns a selector for it, for what the
   *  driver does itself (typing). To click it or send it an event, `act`. */
  async mark(what, finder) {
    const mark = `m${++this.marks}`;
    const found = await this.waitFor(
      what,
      `(() => { const e = ${finder}; if (!e) return false; e.setAttribute('data-smoke', ${js(mark)}); return true; })()`,
    );
    if (!found) throw new Error(`no ${what}`);
    return `[data-smoke="${mark}"]`;
  }

  /** Fails when a control on the screen in front has no name or a text lacks contrast
   *  (`a11y.mjs`, SSH-79); `screen` says which in the failure. */
  async accessible(screen) {
    const problems = await this.driver.evaluate(A11Y_PROBLEMS);
    if (problems.length > 0) throw new Error(`${screen}: ${problems.length} accessibility problems:\n  ${problems.join("\n  ")}`);
    this.log(`${screen}: every control has a name, every text its contrast`);
  }

  async shot(name) {
    const file = join(this.artifacts, `${name}.png`);
    await this.driver.screenshot(file);
    this.log(`screenshot ${file}`);
  }

  text() {
    return this.driver.evaluate(`document.body.innerText`);
  }

  /** Clicks a button by its text: in the open dialog if there is one, else anywhere. With
   *  `label`, by its accessible name (an icon button). */
  async clickButton(text, { label = false } = {}) {
    await this.act(
      `the button "${text}"`,
      `[...(document.querySelector('dialog[open]') ?? document).querySelectorAll('button')]
         .find((b) => !b.disabled && (${label} ? b.getAttribute('aria-label') === ${js(text)} : b.textContent.trim() === ${js(text)}))`,
      `(e) => e.click()`,
    );
    this.log(`clicked "${text}"`);
  }

  /** What finds the field of the open dialog whose label is `label`. */
  fieldFinder(label) {
    return `(() => { const l = [...document.querySelectorAll('dialog[open] label')].find((l) => l.textContent.trim() === ${js(label)});
                     return l && document.getElementById(l.htmlFor); })()`;
  }

  /** The field of the open dialog whose label is `label`. */
  field(label) {
    return this.mark(`the field "${label}"`, this.fieldFinder(label));
  }

  /** Types `text` into the field labelled `label`, after emptying it. */
  async fill(label, text) {
    await this.act(
      `the field "${label}"`,
      this.fieldFinder(label),
      `(e) => { Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(e, '');
                e.dispatchEvent(new Event('input', { bubbles: true })); }`,
    );
    await this.driver.typeInto(await this.field(label), text);
  }

  /** Chooses `value` in the select labelled `label`. */
  async select(label, value) {
    await this.act(
      `the field "${label}"`,
      this.fieldFinder(label),
      `(e) => { Object.getOwnPropertyDescriptor(HTMLSelectElement.prototype, 'value').set.call(e, ${js(value)});
                e.dispatchEvent(new Event('change', { bubbles: true })); }`,
    );
  }

  /** Opens the connection named `name`, as a double click on its row does. */
  async open(name) {
    await this.act(
      `the connection "${name}" in the tree`,
      `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent.startsWith(${js(name)}))`,
      `(e) => e.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))`,
    );
    this.log(`opened "${name}"`);
  }

  /** Waits for a dialog whose text starts with or holds `text`, and returns its text. */
  waitForDialog(text) {
    return this.waitFor(
      `a dialog saying "${text}"`,
      `(() => { const t = document.querySelector('dialog[open]')?.innerText ?? ''; return t.includes(${js(text)}) && t; })()`,
    );
  }

  /** Waits for the active tab's status line to hold `text`. */
  waitForStatus(text) {
    return this.waitFor(
      `the status "${text}"`,
      `(() => { const t = document.querySelector('.tab-panel:not([hidden]) .session-status')?.innerText ?? ''; return t.includes(${js(text)}) && t; })()`,
    );
  }

  /** Like `waitForStatus`, for up to `ms`, but ends at once when the status shows a failure
   *  (`session-trouble`): for a wait that is long on a slow server, not on a broken app. */
  async waitForStatusUnlessTrouble(text, ms) {
    const found = await this.waitFor(
      `the status "${text}" (or a failure)`,
      `(() => { const e = document.querySelector('.tab-panel:not([hidden]) .session-status'); const t = e?.innerText ?? ''; return (t.includes(${js(text)}) || e?.classList.contains('session-trouble')) && t; })()`,
      ms,
    );
    if (!found.includes(text)) throw new Error(`the status became "${found}" while waiting for "${text}"`);
    return found;
  }

  /** Types `secret` in the open dialog's field and answers with the button `action`. The field
   *  must be empty afterwards: the page keeps no secret. */
  async answerSecret(secret, action) {
    const selector = await this.mark(`the dialog's secret field`, `document.querySelector('dialog[open] input')`);
    await this.driver.typeInto(selector, secret);
    await this.clickButton(action);
  }

  /** No secret anywhere in the page: not in its text, its markup or any field. */
  async noSecretInPage(secret) {
    const found = await this.driver.evaluate(
      `document.documentElement.outerHTML.includes(${js(secret)}) ||
       [...document.querySelectorAll('input, textarea')].some((e) => e.value.includes(${js(secret)}))`,
    );
    if (found) throw new Error("a secret stayed in the page");
  }

  /** Types a line in the active tab's terminal, and Enter. */
  async typeInTerminal(line) {
    const selector = await this.mark(
      "the terminal's input",
      `document.querySelector('.tab-panel:not([hidden]) .xterm-helper-textarea')`,
    );
    await this.driver.typeInto(selector, line);
    await this.driver.pressEnter(selector);
    this.log(`typed "${line}" in the terminal`);
  }

  /** Waits for `text` in the active tab's terminal, on a row of its own (not the command's). */
  waitForTerminal(text) {
    return this.waitFor(
      `"${text}" in the terminal`,
      `[...document.querySelectorAll('.tab-panel:not([hidden]) .xterm-rows > div')].some((r) => r.textContent.trim() === ${js(text)})`,
    );
  }

  /** Closes the tab named `name`; a question about its live session is answered yes. With
   *  `asks`, the question must come (a live session), and its text is returned. */
  async closeTab(name, { asks = false } = {}) {
    await this.clickButton(`Close ${name}`, { label: true });
    let asked = null;
    if (asks) {
      asked = await this.waitFor("the question before closing a live session", `document.querySelector('dialog[open]')?.innerText`);
    } else {
      await sleep(300);
      asked = await this.driver.evaluate(`document.querySelector('dialog[open]')?.innerText ?? null`);
    }
    if (asked) {
      this.log(`asked before closing: ${asked.replace(/\s+/g, " ")}`);
      await this.act(
        "the confirmation's action",
        `document.querySelector('dialog[open] .button-danger, dialog[open] .button-primary')`,
        `(e) => e.click()`,
      );
    }
    await this.waitFor(
      `the tab "${name}" closed`,
      `![...document.querySelectorAll('[role=tab]')].some((t) => t.textContent.includes(${js(name)}))`,
    );
    this.log(`closed the tab "${name}"`);
    return asked;
  }
}
