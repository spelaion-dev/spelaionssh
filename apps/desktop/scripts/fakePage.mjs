// A page small enough for Node, for what moves the focus or a node between places
// (src/regions.ts, src/approvalsPlace.ts): elements with a parent, attributes, the selectors those
// modules use, and one focus. As in a browser, an element taken out of the page loses the focus,
// and one behind an open dialog cannot take it. The smoke test does the same in the real page.

/** Whether `element` is what one selector with no spaces says: a tag, `.class`, `[attr]`,
 *  `[attr=value]` and `:not(…)` of those. */
function isOne(element, selector) {
  let rest = selector;
  while (rest !== "") {
    const [taken, tag, name, attribute, value, not] =
      /^(?:([a-z]+)|\.([\w-]+)|\[([\w-]+)(?:=["']?([^\]"']*)["']?)?\]|:not\(([^)]*)\))/.exec(rest) ?? [];
    if (taken === undefined) throw new Error(`the fake page does not know the selector ${selector}`);
    if (tag !== undefined && element.tag !== tag) return false;
    if (name !== undefined && !(element.attributes.class ?? "").split(" ").includes(name)) return false;
    if (attribute !== undefined && (value === undefined ? !(attribute in element.attributes) : element.attributes[attribute] !== value)) return false;
    if (not !== undefined && element.matches(not)) return false;
    rest = rest.slice(taken.length);
  }
  return true;
}

export class FakeElement {
  constructor(tag, attributes = {}, children = []) {
    this.tag = tag;
    this.attributes = attributes;
    this.children = [];
    this.parentNode = null;
    /** Where it is drawn, set by a test that needs it: nowhere otherwise. */
    this.box = { left: 0, top: 0, right: 0, bottom: 0 };
    this.styles = {};
    this.style = { setProperty: (name, value) => (this.styles[name] = value) };
    for (const child of children) this.append(child);
  }
  getBoundingClientRect() {
    return this.box;
  }
  get offsetHeight() {
    return this.box.bottom - this.box.top;
  }
  hasAttribute(name) {
    return name in this.attributes;
  }
  setAttribute(name, value) {
    this.attributes[name] = value;
  }
  removeAttribute(name) {
    delete this.attributes[name];
  }
  scrollIntoView() {
    this.broughtIntoSight = true;
  }
  append(child) {
    child.remove();
    this.children.push(child);
    child.parentNode = this;
  }
  remove() {
    if (this.parentNode === null) return;
    // What had the focus in it loses it, as when a browser takes a node out or moves it.
    const page = this.page();
    if (page !== null && this.contains(page.activeElement)) page.activeElement = page.body;
    this.parentNode.children = this.parentNode.children.filter((child) => child !== this);
    this.parentNode = null;
  }
  page() {
    return this.parentNode === null ? (this.owner ?? null) : this.parentNode.page();
  }
  get isConnected() {
    return this.page() !== null;
  }
  get childElementCount() {
    return this.children.length;
  }
  get tabIndex() {
    return Number(this.attributes.tabindex ?? 0);
  }
  contains(other) {
    for (let at = other; at !== null; at = at.parentNode) if (at === this) return true;
    return false;
  }
  matches(selector) {
    return selector.split(",").some((one) => {
      const parts = one.trim().split(/\s+/);
      if (!isOne(this, parts.pop())) return false;
      for (let at = this.parentNode; at !== null && parts.length > 0; at = at.parentNode) if (isOne(at, parts.at(-1))) parts.pop();
      return parts.length === 0;
    });
  }
  closest(selector) {
    for (let at = this; at !== null; at = at.parentNode) if (at.matches(selector)) return at;
    return null;
  }
  querySelectorAll(selector) {
    return this.children.flatMap((child) => [...(child.matches(selector) ? [child] : []), ...child.querySelectorAll(selector)]);
  }
  querySelector(selector) {
    return this.querySelectorAll(selector)[0] ?? null;
  }
  getClientRects() {
    return this.isConnected && this.closest("[hidden]") === null ? [{}] : [];
  }
  focus() {
    const page = this.page();
    if (page === null) return;
    const front = page.querySelectorAll("dialog[open]").at(-1);
    if (front !== undefined && !front.contains(this)) return;
    page.activeElement = this;
    page.focused?.(this);
  }
}

/** Tells nothing on its own: `resized(element)` says that one it observes changed size. */
class FakeResizeObserver {
  static all = new Set();
  constructor(tell) {
    this.tell = tell;
    this.observed = new Set();
    FakeResizeObserver.all.add(this);
  }
  observe(element) {
    this.observed.add(element);
  }
  unobserve(element) {
    this.observed.delete(element);
  }
  disconnect() {
    this.observed.clear();
    FakeResizeObserver.all.delete(this);
  }
}

/** `element` is drawn at `box` from now on, and who observes it is told. */
export function resized(element, box) {
  element.box = box;
  for (const observer of [...FakeResizeObserver.all]) if (observer.observed.has(element)) observer.tell();
}

/** An element: `make("div", "class names", child…)`, with attributes in an object if it has more. */
export function make(tag, attributes, ...children) {
  return new FakeElement(tag, typeof attributes === "string" ? { class: attributes } : attributes, children);
}

/** A page holding `children`, which stands as `document` too. */
export function fakePage(...children) {
  const body = make("body", {}, ...children);
  const page = {
    body,
    activeElement: body,
    /** Heard at each focus, as a `focusin` listener. */
    focused: null,
    querySelector: (selector) => body.querySelector(selector),
    querySelectorAll: (selector) => body.querySelectorAll(selector),
  };
  body.owner = page;
  globalThis.HTMLElement = FakeElement;
  globalThis.document = page;
  globalThis.window = { addEventListener: () => {}, removeEventListener: () => {} };
  globalThis.requestAnimationFrame = (then) => then();
  globalThis.ResizeObserver = FakeResizeObserver;
  return page;
}
