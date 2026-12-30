// What the smoke test does in the page (SSH-348): smoke/page.mjs finds an element and acts on it
// in one call, since the page can draw it again, as another element, between two.
import { test } from "node:test";
import assert from "node:assert/strict";
import { Page } from "../smoke/page.mjs";

/** An element of the pretended page: it remembers what was done to it. */
class Element {
  constructor(page, text) {
    this.page = page;
    this.textContent = text;
    this.attributes = new Map();
  }
  getAttribute(name) {
    return this.attributes.get(name) ?? null;
  }
  setAttribute(name, value) {
    this.attributes.set(name, value);
  }
  getBoundingClientRect() {
    return { left: 0, top: 0 };
  }
  dispatchEvent(event) {
    this.page.done.push(`${event.type} on ${this.textContent}`);
  }
  click() {
    if (this.page.breaks) throw new Error("the click broke");
    this.page.done.push(`click on ${this.textContent}`);
  }
}

/** A page with one element, drawn again as another after every call, as a list read again is.
 *  `after` is how many calls find nothing before it is there. */
function redrawn(text, { after = 0, breaks = false } = {}) {
  const page = { done: [], calls: 0, breaks };
  let drawn = [];
  const draw = () => {
    drawn = page.calls >= after ? [new Element(page, text)] : [];
  };
  draw();
  const document = {
    querySelector: (selector) => {
      const mark = /^\[data-smoke="(.*)"\]$/.exec(selector)?.[1];
      return mark === undefined ? null : (drawn.find((e) => e.getAttribute("data-smoke") === mark) ?? null);
    },
    querySelectorAll: () => drawn,
  };
  class MouseEvent {
    constructor(type) {
      this.type = type;
    }
  }
  page.driver = {
    async evaluate(expression) {
      page.calls += 1;
      try {
        return new Function("document", "MouseEvent", `return (${expression});`)(document, MouseEvent);
      } finally {
        draw();
      }
    },
  };
  return page;
}

const smoke = (page) => new Page(page.driver, () => {}, "");
const row = (name) => `[...document.querySelectorAll('[role=treeitem]')].find((e) => e.textContent === '${name}')`;

test("a button drawn again after every call is clicked", async () => {
  const page = redrawn("Save");
  await smoke(page).clickButton("Save");
  assert.deepEqual(page.done, ["click on Save"]);
});

test("a row drawn again after every call opens its menu, and its connection", async () => {
  const page = redrawn("ana");
  await smoke(page).openMenu("the row", row("ana"));
  await smoke(page).open("ana");
  assert.deepEqual(page.done, ["contextmenu on ana", "dblclick on ana"]);
});

test("an element not there yet is waited for, and acted on once", async () => {
  const page = redrawn("ana", { after: 2 });
  await smoke(page).act("the row", row("ana"), "(e) => e.click()");
  assert.deepEqual(page.done, ["click on ana"]);
  assert.equal(page.calls, 3);
});

test("an action that fails is not tried again, and says why", async () => {
  const page = redrawn("Save", { breaks: true });
  await assert.rejects(smoke(page).clickButton("Save"), /the button "Save": Error: the click broke/);
  assert.equal(page.calls, 1);
});

test("a call that fails is not made again: it may have acted", async () => {
  let calls = 0;
  const driver = {
    evaluate: () => {
      calls += 1;
      return Promise.reject(new Error("the page closed its connection"));
    },
  };
  await assert.rejects(new Page(driver, () => {}, "").clickButton("Save"), /the page closed its connection/);
  assert.equal(calls, 1);
});

test("an element is looked for once at least, however little time there is", async () => {
  const page = redrawn("ana");
  await smoke(page).act("the row", row("ana"), "(e) => e.click()", 0);
  assert.deepEqual(page.done, ["click on ana"]);
});

test("an element that never comes fails, naming it and what the last look said", async () => {
  const page = redrawn("ana");
  await assert.rejects(smoke(page).act("the row", row("carlos"), "(e) => e.click()", 1), /timed out waiting for the row$/);
  await assert.rejects(smoke(page).act("the row", "nothing.here", "(e) => e.click()", 1), /timed out waiting for the row \(ReferenceError: nothing is not defined\)/);
  assert.deepEqual(page.done, []);
});
