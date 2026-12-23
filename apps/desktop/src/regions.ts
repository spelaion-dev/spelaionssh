// The window's regions, and the keys that move the focus between them (SSH-209): the title bar
// (SSH-235), the activity bar, the side panel, the tab strip (or the welcome screen), then the
// focused pane's terminal and what is beside it (its files, this computer's files, its
// containers or Kubernetes), and last the agents' calls waiting for approval, while there is one
// (SSH-351). With a dialog open, only the dialog in front and those calls. A focused terminal
// keeps Tab for the shell, so these keys are the way out of it and back. Their defaults are
// Ctrl+F6 and Ctrl+Shift+F6, not F6: plain function keys stay with the programs in a terminal
// (Midnight Commander's Move, htop's sort), which the owner chose over VS Code's F6.

/** The region `step` away from the one at `at` among `count`, around the ends; from none (`at`
 *  of -1), forward is the first and back the last. `null` when there is none to go to. */
export function stepRegion(at: number, count: number, step: 1 | -1): number | null {
  if (count <= 0) return null;
  if (at < 0 || at >= count) return step === 1 ? 0 : count - 1;
  return (at + step + count) % count;
}

/** What a region is, in the page: the elements that are one, in the window's order. Those
 *  inside the focused pane are found within it, so another pane's or tab's never count. */
// A full page (the MCP agents page) stands where the side panel and the workspace were.
const WINDOW_REGIONS = [".title-bar", ".activity-bar", "aside.sidebar", ".full-page", ".tab-strip[role=tablist]", ".welcome"];
// Drawn in the dialog in front, when there is one (approvalsPlace.ts).
const APPROVALS = ".approvals";
const PANE_REGIONS = ".xterm, .files, .containers-panel";
// A split tab's focused pane; a tab that is not split is one pane, and does not mark it.
const FOCUSED_PANE = ".tab-panel:not([hidden]) .pane[data-focused]";
const TAB_IN_FRONT = ".tab-panel:not([hidden])";
const FOCUSABLE =
  'button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])';

function shown(element: Element): boolean {
  return element instanceof HTMLElement && element.getClientRects().length > 0 && !element.closest("[hidden], [inert]");
}

/** The regions the window shows now, in order. With a dialog open, the calls waiting for approval
 *  and then the dialog they are drawn in, the rest being out of reach: none when no call waits. */
export function regionsNow(root: Document): Element[] {
  const cards = root.querySelector(APPROVALS);
  const waiting = cards !== null && cards.childElementCount > 0 ? [cards] : [];
  if (root.querySelector("dialog[open]") !== null) {
    const front = waiting[0]?.closest("dialog[open]") ?? null;
    return front === null ? [] : [...waiting, front];
  }
  const regions = WINDOW_REGIONS.flatMap((selector) => [...root.querySelectorAll(selector)]);
  const pane = root.querySelector(FOCUSED_PANE) ?? root.querySelector(TAB_IN_FRONT);
  // A region inside another (an explorer's own panels) belongs to the outer one.
  const inPane = pane === null ? [] : [...pane.querySelectorAll(PANE_REGIONS)].filter((element, _, all) => !all.some((other) => other !== element && other.contains(element)));
  return [...regions, ...inPane, ...waiting].filter(shown);
}

/** Which region an element is in: the first that holds it, as a dialog holds the calls too. */
function regionOf(regions: readonly Element[], element: Element): number {
  return regions.findIndex((region) => region.contains(element));
}

/** Where the focus goes in a region it was not in: a terminal's input, else the control that
 *  holds the region's tab stop, else its first control. */
export function entryOf(region: Element): HTMLElement | null {
  if (region.matches(".xterm")) return region.querySelector<HTMLElement>(".xterm-helper-textarea");
  const candidates = [...region.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((element) => shown(element) && element.tabIndex >= 0);
  return candidates[0] ?? null;
}

/** Moves the focus to the region `step` away from the one it is in, back where it was last in
 *  that region when that is still there (`last`, kept by `rememberFocus`). Returns whether it
 *  moved. */
export function moveRegion(root: Document, step: 1 | -1, last: WeakMap<Element, HTMLElement>): boolean {
  const regions = regionsNow(root);
  const active = root.activeElement;
  const at = active === null ? -1 : regionOf(regions, active);
  // What it leaves may have had the focus since before it was a region: a dialog is one only
  // while a call waits.
  if (at !== -1 && active instanceof HTMLElement && regions[at] !== undefined) last.set(regions[at], active);
  for (let tried = 0, from = at; tried < regions.length; tried++) {
    const to = stepRegion(from, regions.length, step);
    const region = to === null ? undefined : regions[to];
    if (to === null || region === undefined) return false;
    const before = last.get(region);
    const target = before !== undefined && before.isConnected && region.contains(before) && shown(before) ? before : entryOf(region);
    if (target !== null) {
      target.focus();
      if (root.activeElement === target) return true;
    }
    // A region with nothing to focus is passed over.
    from = to;
  }
  return false;
}

/** Keeps, for each region, what last had the focus in it: listened to on `focusin`. */
export function rememberFocus(root: Document, target: EventTarget | null, last: WeakMap<Element, HTMLElement>): void {
  if (!(target instanceof HTMLElement)) return;
  const regions = regionsNow(root);
  const region = regions[regionOf(regions, target)];
  if (region !== undefined) last.set(region, target);
}
