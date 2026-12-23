// The files panel beside a terminal and its two lists (src/filesPanel.ts, SSH-266): the
// panel's width and the lists' share, their minimums, clamping when the window shrinks, the
// defaults, the columns a list has room for, and the window's sizes as they are kept.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  barForm,
  clampedWidth,
  DEFAULT_SIZES,
  draggedShare,
  draggedWidth,
  fittingColumns,
  localShare,
  minPanelWidth,
  panelWidth,
  pixels,
  restoredSizes,
  shareSeparator,
  sizesStore,
  steppedShare,
  steppedWidth,
  widthSeparator,
} from "../src/filesPanel.ts";

/** As the tokens say: a 6px splitter, a 240px terminal, 160px lists, a 520px panel. */
const room = (total, twoLists = false) => ({
  total,
  splitter: 6,
  minTerminal: 240,
  minPanel: minPanelWidth(160, 6, twoLists),
  defaultWidth: 520,
});

test("the panel is its default width until the person chooses one", () => {
  assert.equal(panelWidth(DEFAULT_SIZES, room(1400)), 520);
  assert.equal(panelWidth({ width: 700, localShare: null }, room(1400)), 700);
});

test("neither the terminal nor the panel gets under its minimum", () => {
  assert.equal(clampedWidth(40, room(1400)), 160);
  assert.equal(clampedWidth(5000, room(1400)), 1400 - 6 - 240);
  // Both lists shown: the panel holds two lists and their splitter.
  assert.equal(minPanelWidth(160, 6, true), 326);
  assert.equal(clampedWidth(200, room(1400, true)), 326);
});

test("a window that shrinks clamps the width shown, and the width chosen comes back when it grows", () => {
  const sizes = { width: 900, localShare: null };
  assert.equal(panelWidth(sizes, room(1000)), 1000 - 6 - 240);
  assert.equal(panelWidth(sizes, room(1600)), 900);
  // Too narrow for both minimums: each keeps its share of what there is, neither disappears.
  const narrow = panelWidth(sizes, room(206));
  assert.ok(narrow > 0 && narrow < 200);
  assert.equal(narrow, (200 * 160) / 400);
});

test("dragging left widens the panel, right narrows it, within the minimums", () => {
  assert.equal(draggedWidth(520, -100, room(1400)), 620);
  assert.equal(draggedWidth(520, 100, room(1400)), 420);
  assert.equal(draggedWidth(520, 1000, room(1400)), 160);
  assert.equal(draggedWidth(520, -2000, room(1400)), 1154);
});

test("an arrow key moves the splitter by a twentieth of the room, toward its side", () => {
  const r = room(1006);
  assert.equal(steppedWidth(520, -1, r), 570);
  assert.equal(steppedWidth(520, 1, r), 470);
  assert.equal(steppedWidth(170, 1, r), 160);
});

test("the splitter says where it stands as the terminal's share of the room", () => {
  const r = room(1006);
  assert.deepEqual(widthSeparator(500, r), { now: 50, min: 24, max: 84 });
  assert.deepEqual(widthSeparator(100, room(0)), { now: 0, min: 0, max: 0 });
});

test("two lists start at half each, and neither gets under its minimum", () => {
  assert.equal(localShare(null, 526, 6, 160), 0.5);
  assert.equal(localShare(0.1, 526, 6, 160), 160 / 520);
  assert.equal(localShare(0.95, 526, 6, 160), 1 - 160 / 520);
  // No room for both minimums: half each.
  assert.equal(localShare(0.2, 300, 6, 160), 0.5);
});

test("the lists' splitter drags and steps this machine's share, within the minimums", () => {
  assert.equal(draggedShare(0.5, 52, 526, 6, 160), 0.6);
  assert.equal(draggedShare(0.5, -1000, 526, 6, 160), 160 / 520);
  assert.ok(Math.abs(steppedShare(0.5, 1, 526, 6, 160) - 0.55) < 1e-9);
  assert.ok(Math.abs(steppedShare(0.5, -1, 526, 6, 160) - 0.45) < 1e-9);
  assert.deepEqual(shareSeparator(0.5, 526, 6, 160), { now: 50, min: 31, max: 69 });
});

test("a list hides its columns from the right when it is too narrow, Name the last one left", () => {
  const columns = [80, 132, 92];
  // Name 120, padding 24, a gap of 8 before each column.
  assert.equal(fittingColumns(472, columns, 120, 8, 24), 3);
  assert.equal(fittingColumns(471, columns, 120, 8, 24), 2);
  assert.equal(fittingColumns(372, columns, 120, 8, 24), 2);
  assert.equal(fittingColumns(371, columns, 120, 8, 24), 1);
  assert.equal(fittingColumns(232, columns, 120, 8, 24), 1);
  assert.equal(fittingColumns(231, columns, 120, 8, 24), 0);
  assert.equal(fittingColumns(60, columns, 120, 8, 24), 0);
  assert.equal(fittingColumns(500, columns.slice(0, 2), 120, 8, 24), 2);
});

test("a token's length is read in pixels; none is 0", () => {
  assert.equal(pixels(" 520px"), 520);
  assert.equal(pixels(""), 0);
});

test("the sizes restored keep only what can be a size", () => {
  assert.deepEqual(restoredSizes({ filesWidth: 640, filesLocalShare: 0.4 }), { width: 640, localShare: 0.4 });
  assert.deepEqual(restoredSizes({ filesWidth: -1, filesLocalShare: 1 }), DEFAULT_SIZES);
  assert.deepEqual(restoredSizes({ filesWidth: Number.NaN, filesLocalShare: 0 }), DEFAULT_SIZES);
});

test("the window's sizes tell their readers of a change, and only of a change", () => {
  const store = sizesStore();
  let told = 0;
  const stop = store.subscribe(() => told++);
  store.set({ width: 600, localShare: null });
  store.set({ width: 600, localShare: null });
  assert.equal(told, 1);
  assert.deepEqual(store.get(), { width: 600, localShare: null });
  stop();
  store.set(DEFAULT_SIZES);
  assert.equal(told, 1);
  assert.deepEqual(store.get(), DEFAULT_SIZES);
});

// The explorer's bar beside a terminal, inside its padding: two tick boxes with their texts, and up,
// new folder, this computer's files and hide, 24 px each and 6 apart. The path field's padding and
// border take 18, and it keeps 56 beside a menu.
const BAR = { texts: [100, 130], buttons: 4, icon: 24, gap: 6, chrome: 18, path: 56 };

test("a path bar has its tick boxes' texts only while the path keeps some room (SSH-380)", () => {
  const needed = 18 + 230 + 4 * 24 + 6 * 6;
  assert.deepEqual(barForm({ ...BAR, width: needed + 1 }), { kind: "texts" });
  assert.deepEqual(barForm({ ...BAR, width: needed }), { kind: "icons" }, "a field with no room for a path is not in sight");
  assert.deepEqual(barForm({ ...BAR, width: needed + 1, buttons: 5 }), { kind: "icons" }, "one more button");
});

test("a path bar has a menu only where its icon buttons do not fit, and never one too many beside it (SSH-385)", () => {
  const icons = 18 + 6 * 30;
  assert.deepEqual(barForm({ ...BAR, width: icons + 1 }), { kind: "icons" });
  const taken = (stay) => 56 + 30 * (stay + 1);
  for (let width = 0; width <= icons; width += 1) {
    const form = barForm({ ...BAR, width });
    assert.equal(form.kind, "menu", `${width} px`);
    assert.ok(form.stay >= 0 && form.stay < 6, `${width} px: ${form.stay} stay`);
    if (form.stay > 0) assert.ok(taken(form.stay) <= width, `${width} px do not hold the ${form.stay} that stay`);
    assert.ok(taken(form.stay + 1) > width, `${width} px hold one more than ${form.stay}`);
  }
});

test("a bar with few controls keeps at least one in its menu, and its button in sight (SSH-385)", () => {
  // This computer's side: up and hidden files, in a pane split in two.
  const local = { ...BAR, texts: [100], buttons: 1 };
  assert.deepEqual(barForm({ ...local, width: 57 }), { kind: "menu", stay: 0 });
  assert.deepEqual(barForm({ ...local, width: 79 }), { kind: "icons" });
  assert.deepEqual(barForm({ ...local, width: 78, path: 0 }), { kind: "menu", stay: 1 });
});
