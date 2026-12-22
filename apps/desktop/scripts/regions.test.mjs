// The keys that move the focus between the window's regions (src/regions.ts, SSH-209): the
// order around the ends, and their defaults, which a focused terminal lets through. And the
// agents' calls waiting for approval (SSH-351), which the keys reach from a terminal and from a
// dialog, and which nothing else gives the focus to.
import assert from "node:assert/strict";
import { test } from "node:test";
import { bindings, commandFor, isShellKey } from "../src/keymap.ts";
import { moveRegion, rememberFocus, stepRegion } from "../src/regions.ts";
import { fakePage, make } from "./fakePage.mjs";

test("the next and previous region go around the ends", () => {
  assert.equal(stepRegion(0, 5, 1), 1);
  assert.equal(stepRegion(4, 5, 1), 0);
  assert.equal(stepRegion(0, 5, -1), 4);
  assert.equal(stepRegion(3, 5, -1), 2);
});

test("from no region, forward is the first and back the last", () => {
  assert.equal(stepRegion(-1, 5, 1), 0);
  assert.equal(stepRegion(-1, 5, -1), 4);
  assert.equal(stepRegion(9, 5, 1), 0);
  assert.equal(stepRegion(0, 0, 1), null);
});

test("Ctrl+F6 and Ctrl+Shift+F6 by default, which a focused terminal lets through", () => {
  const keys = bindings({});
  assert.equal(commandFor("Ctrl+F6", keys), "next_region");
  assert.equal(commandFor("Ctrl+Shift+F6", keys), "previous_region");
  assert.equal(isShellKey("Ctrl+F6"), false);
  assert.equal(isShellKey("Ctrl+Shift+F6"), false);
  // Plain F6 stays the terminal's programs' (Midnight Commander, htop).
  assert.equal(commandFor("F6", keys), null);
});

test("the person's own keys replace them", () => {
  const keys = bindings({ next_region: "F6", previous_region: "Shift+F6" });
  assert.equal(commandFor("F6", keys), "next_region");
  assert.equal(commandFor("Ctrl+F6", keys), null);
});

const button = (name) => make("button", { name });
const card = (name) => make("section", "approval-card", button(`${name}: refuse`), button(`${name}: approve`));

/** A window with a terminal in front and the calls' cards: `press` is Ctrl+F6, or with -1
 *  Ctrl+Shift+F6, and says what has the focus after it. */
function window(...cards) {
  const terminal = make("textarea", { class: "xterm-helper-textarea", name: "terminal" });
  const holder = make("div", "approvals", ...cards);
  const page = fakePage(
    make("div", "title-bar", button("title bar")),
    make("div", "activity-bar", button("activity bar")),
    make("div", "tab-panel", make("div", "xterm", terminal)),
    holder,
  );
  const last = new WeakMap();
  page.focused = (element) => rememberFocus(page, element, last);
  const at = () => page.activeElement.attributes.name ?? "nothing";
  const press = (step = 1) => (moveRegion(page, step, last), at());
  /** A dialog with these controls, opened over the page with the cards in it (approvalsPlace.ts). */
  const open = (...controls) => {
    const dialog = make("dialog", { open: "" }, ...controls);
    page.body.append(dialog);
    controls[0].focus();
    dialog.append(holder);
    return dialog;
  };
  const focus = (name) => page.querySelectorAll("[name]").find((element) => element.attributes.name === name).focus();
  return { terminal, holder, press, open, focus };
}

test("the calls waiting for approval are a region after the terminal, both ways", () => {
  const { terminal, press } = window(card("deploy"));
  terminal.focus();
  assert.equal(press(), "deploy: refuse");
  assert.equal(press(), "title bar");
  assert.equal(press(-1), "deploy: refuse");
  assert.equal(press(-1), "terminal");
});

test("with no call waiting there is no such region, though its place is in the page", () => {
  const { terminal, press } = window();
  terminal.focus();
  assert.equal(press(), "title bar");
  assert.equal(press(-1), "terminal");
});

test("with a dialog open the keys go between it and the calls, and to nothing behind it", () => {
  const { press, open, focus } = window(card("deploy"));
  open(make("input", { name: "first field" }), make("input", { name: "second field" }));
  focus("second field");
  assert.equal(press(), "deploy: refuse");
  assert.equal(press(), "second field", "the field the person left has the focus again");
  assert.equal(press(-1), "deploy: refuse");
  focus("deploy: approve");
  assert.equal(press(-1), "second field");
});

test("a call that arrives while the person types in a dialog is reached, and the field found again", () => {
  const { press, open, focus, holder } = window();
  open(make("input", { name: "first field" }), make("input", { name: "second field" }));
  focus("second field");
  holder.append(card("deploy"));
  assert.equal(press(), "deploy: refuse");
  assert.equal(press(), "second field");
});

test("with a dialog open and no call waiting the keys move nothing", () => {
  const { press, open } = window();
  open(make("input", { name: "field" }), button("save"));
  assert.equal(press(), "field");
  assert.equal(press(-1), "field");
});

test("a call whose card has gone does not keep the focus's place for the next one", () => {
  const { terminal, holder, press, focus } = window(card("deploy"));
  terminal.focus();
  press();
  focus("deploy: approve");
  holder.children[0].remove();
  holder.append(card("erase"));
  terminal.focus();
  assert.equal(press(), "erase: refuse");
});
