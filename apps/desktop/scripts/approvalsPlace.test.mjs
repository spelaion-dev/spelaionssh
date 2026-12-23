// Where the cards of the agents' calls waiting for approval are drawn (src/approvalsPlace.ts,
// SSH-351): in the dialog in front, as the browser makes everything outside a modal dialog
// unreachable. A dialog they would cover makes room for them (SSH-375). ADR-034's rule holds wherever they are: no card takes the focus, not even back.
import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import { dialogCloses, dialogOpens, focusToGiveBack, placeCards } from "../src/approvalsPlace.ts";
import { fakePage, make, resized } from "./fakePage.mjs";

let page, holder, approve, terminal, takeAway;

/** A dialog in the page, opened as `Dialog` does. */
function opened() {
  const dialog = make("dialog", { open: "" }, make("input", {}));
  page.body.append(dialog);
  dialogOpens(dialog);
  dialog.children[0].focus();
  return dialog;
}

/** Closed as React does: `Dialog`'s cleanup, then the element goes. */
function closed(dialog) {
  dialogCloses(dialog);
  dialog.remove();
}

beforeEach(() => {
  takeAway?.();
  terminal = make("textarea", {});
  page = fakePage(terminal);
  approve = make("button", {});
  holder = make("div", "approvals", make("section", "approval-card", approve));
  takeAway = placeCards(holder);
});

test("with no dialog the cards are in the page", () => {
  assert.equal(holder.parentNode, page.body);
});

test("the cards are in the dialog in front, and back in the page once it closes", () => {
  const dialog = opened();
  assert.equal(holder.parentNode, dialog);
  closed(dialog);
  assert.equal(holder.parentNode, page.body);
  assert.ok(approve.isConnected, "the card is the same one, never drawn again");
});

test("with a dialog over another the cards are in the one in front, whichever closes first", () => {
  const under = opened();
  const over = opened();
  assert.equal(holder.parentNode, over);
  closed(over);
  assert.equal(holder.parentNode, under);
  const again = opened();
  approve.focus();
  closed(under);
  assert.equal(holder.parentNode, again);
  assert.equal(page.activeElement, approve, "the person who went to a card is still on it");
  closed(again);
  assert.equal(holder.parentNode, page.body);
});

test("cards that start being drawn with a dialog open are in it", () => {
  takeAway();
  assert.ok(!holder.isConnected);
  const dialog = opened();
  takeAway = placeCards(holder);
  assert.equal(holder.parentNode, dialog);
  closed(dialog);
});

test("moving the cards gives them no focus, and takes it from nothing", () => {
  terminal.focus();
  const dialog = opened();
  assert.equal(page.activeElement, dialog.children[0]);
  const over = opened();
  assert.equal(page.activeElement, over.children[0]);
  closed(over);
  closed(dialog);
  assert.notEqual(page.activeElement, approve);
});

test("a dialog that closes never gives the focus back to a card", () => {
  // Its Enter, still held, would answer the call.
  terminal.focus();
  assert.equal(focusToGiveBack(page.activeElement), terminal);
  approve.focus();
  assert.equal(focusToGiveBack(page.activeElement), null);
  assert.equal(focusToGiveBack(null), null);
});

const box = (left, top, right, bottom) => ({ left, top, right, bottom });
const cardsBox = box(700, 620, 1260, 784);
const nothing = box(1260, 784, 1260, 784);
const roomIn = (dialog) => (dialog.hasAttribute("data-makes-room") ? dialog.styles["--approvals-h"] : null);

test("a dialog the cards would cover makes room for them, as much as they need, until none is left", () => {
  const dialog = opened();
  resized(dialog, box(260, 80, 1020, 720));
  assert.equal(roomIn(dialog), null, "no call waits");
  resized(holder, cardsBox);
  assert.equal(roomIn(dialog), "164px");
  assert.ok(dialog.children[0].broughtIntoSight, "the field with the focus stays in sight");
  // Shorter now, it no longer touches them: it goes on making room, and for a second card too.
  resized(dialog, box(260, 8, 1020, 612));
  assert.equal(roomIn(dialog), "164px");
  resized(holder, box(700, 456, 1260, 784));
  assert.equal(roomIn(dialog), "328px");
  resized(holder, nothing);
  assert.equal(roomIn(dialog), null);
  resized(dialog, box(260, 80, 1020, 720));
  resized(holder, cardsBox);
  assert.equal(roomIn(dialog), "164px", "and for the next call");
  closed(dialog);
});

test("a dialog the cards do not reach stays as it is, until it grows under them", () => {
  const dialog = opened();
  resized(dialog, box(440, 300, 840, 500));
  resized(holder, cardsBox);
  assert.equal(roomIn(dialog), null);
  resized(dialog, box(440, 100, 840, 700));
  assert.equal(roomIn(dialog), "164px");
  closed(dialog);
});

test("a dialog that opens over the cards, or comes back to the front, makes room for them", () => {
  resized(holder, cardsBox);
  const under = opened();
  resized(under, box(260, 100, 1020, 700));
  assert.equal(roomIn(under), "164px");
  const over = opened();
  resized(over, box(260, 24, 1020, 776));
  assert.equal(roomIn(over), "164px");
  // Another call came meanwhile.
  resized(holder, box(700, 456, 1260, 784));
  closed(over);
  assert.equal(roomIn(under), "328px");
  resized(holder, nothing);
  closed(under);
});
