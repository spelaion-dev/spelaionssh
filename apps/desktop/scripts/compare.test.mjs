// The comparison dialog's logic (FILE-11): every entry, action and total as text in both
// languages, and nothing to start until a direction leaves something to do.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { actionText, countOf, fileText, foundText, hasWork, isFolder, planText, SHOWN, sides } from "../src/compare.ts";

const locale = (lang) => JSON.parse(readFileSync(new URL(`../src/locales/${lang}/shell.json`, import.meta.url), "utf8"));
const lookup = (tree, key) => key.split(".").reduce((node, part) => node?.[part], tree);
/** The text exists in both languages, and every value it names is given. */
const isText = ({ key, values }) => {
  for (const lang of ["en", "es"]) {
    const text = lookup(locale(lang), key);
    assert.equal(typeof text, "string", `${lang} ${key}`);
    for (const name of text.matchAll(/{{(\w+)}}/g)) assert.ok(name[1] in values, `${lang} ${key} ${name[1]}`);
  }
};

const here = { size: 5, modified: 1_700_000_000 };
const there = { size: 9, modified: null };
const FOUND = [
  { kind: "folders" },
  { kind: "folderHere" },
  { kind: "folderThere" },
  { kind: "onlyHere", here },
  { kind: "onlyThere", there },
  { kind: "different", here, there },
  { kind: "same", here, there },
  ...["link", "special", "fileAndFolder", "nameNotHere", "nameNotThere", "onlyCaseDiffers", "listedTwice", "unfinished"].map((kind) => ({
    kind: "setAside",
    why: { kind },
  })),
  { kind: "setAside", why: { kind: "notReadHere", message: "denied" } },
  { kind: "setAside", why: { kind: "notReadThere", message: "denied" } },
];
const REVIEW = {
  revision: 1, onlyHere: 2, onlyThere: 3, different: 4, same: 5, setAside: 6, bySize: 0, serverWithoutTimes: false,
  direction: null, deletes: false, foldersMade: 0, copied: 0, replaced: 0, deleted: 0, bytes: 0,
};

test("what an entry is, and what is done with it, is said in both languages", () => {
  FOUND.map(foundText).forEach(isText);
  for (const action of ["nothing", "makeFolder", "copy", "replace", "delete"]) isText({ key: actionText(action), values: {} });
  for (const shown of SHOWN) isText({ key: `compare.shown.${shown}`, values: { count: "" } });
  assert.deepEqual(FOUND.filter(isFolder).map((found) => found.kind), ["folders", "folderHere", "folderThere"]);
});

test("each side's file is shown where it is, and a time it does not have is not invented", () => {
  assert.deepEqual(sides(FOUND[3]), { here, there: null });
  assert.deepEqual(sides(FOUND[4]), { here: null, there });
  assert.deepEqual(sides(FOUND[5]), { here, there });
  assert.deepEqual(sides(FOUND[7]), { here: null, there: null });
  assert.equal(fileText(null, "en"), "");
  assert.equal(fileText(there, "en"), "9 B");
  assert.ok(fileText(here, "en").startsWith("5 B · "));
});

test("the differences are all but the same", () => {
  assert.deepEqual(SHOWN.map((shown) => countOf(REVIEW, shown)), [15, 2, 3, 4, 5, 6]);
});

test("there is a plan once a direction is chosen, and work only when it does something", () => {
  assert.equal(planText(REVIEW, "en"), null);
  assert.equal(hasWork(REVIEW), false);
  assert.equal(planText({ ...REVIEW, direction: "toServer" }, "en").key, "compare.plan.nothing");
  for (const some of [{ foldersMade: 1 }, { copied: 1 }, { replaced: 1 }, { deleted: 1, deletes: true }]) {
    const review = { ...REVIEW, direction: "toServer", ...some };
    assert.equal(hasWork(review), true);
    const plan = planText(review, "en");
    isText(plan);
    assert.equal(plan.key, some.deletes ? "compare.plan.withDeletions" : "compare.plan.copies");
  }
});
