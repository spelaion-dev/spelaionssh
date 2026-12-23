// The comparison dialog's logic that needs no window (FILE-11): what an entry is on the two
// sides, what the synchronisation does with it, and what it does in all, as text. The core
// compares and plans; the page only says it.
import type { CompareRowItem, ReviewItem, SetAsideItem, ShownItem, SideFileItem, SyncActionItem, SyncDirectionItem } from "./bindings";
import { dateText, sizeText } from "./explorer.ts";
import type { Text } from "./transfers.ts";

/** The groups the list can show, in the order they are offered. */
export const SHOWN: readonly ShownItem[] = ["differences", "onlyHere", "onlyThere", "different", "same", "setAside"];

/** How many entries a group has: all but the same ones for `differences`. */
export function countOf(review: ReviewItem, shown: ShownItem): number {
  switch (shown) {
    case "differences":
      return review.onlyHere + review.onlyThere + review.different + review.setAside;
    case "onlyHere":
      return review.onlyHere;
    case "onlyThere":
      return review.onlyThere;
    case "different":
      return review.different;
    case "same":
      return review.same;
    case "setAside":
      return review.setAside;
    default: {
      const unknown: never = shown;
      return unknown;
    }
  }
}

/** Why an entry is not compared, as a sentence. */
export function setAsideText(why: SetAsideItem): Text {
  switch (why.kind) {
    case "notReadHere":
    case "notReadThere":
      return { key: `compare.setAside.${why.kind}`, values: { message: why.message } };
    case "link":
    case "special":
    case "fileAndFolder":
    case "nameNotHere":
    case "nameNotThere":
    case "onlyCaseDiffers":
    case "listedTwice":
    case "unfinished":
      return { key: `compare.setAside.${why.kind}`, values: {} };
    default: {
      const unknown: never = why;
      return unknown;
    }
  }
}

/** The file each side has, where it has one. */
export function sides(found: CompareRowItem["found"]): { readonly here: SideFileItem | null; readonly there: SideFileItem | null } {
  switch (found.kind) {
    case "onlyHere":
      return { here: found.here, there: null };
    case "onlyThere":
      return { here: null, there: found.there };
    case "different":
    case "same":
      return { here: found.here, there: found.there };
    case "folders":
    case "folderHere":
    case "folderThere":
    case "setAside":
      return { here: null, there: null };
    default: {
      const unknown: never = found;
      return unknown;
    }
  }
}

/** Whether the row is a folder. */
export function isFolder(found: CompareRowItem["found"]): boolean {
  return found.kind === "folders" || found.kind === "folderHere" || found.kind === "folderThere";
}

/** What an entry is, as a sentence. */
export function foundText(found: CompareRowItem["found"]): Text {
  if (found.kind === "setAside") return setAsideText(found.why);
  return { key: `compare.found.${found.kind}`, values: {} };
}

/** What the synchronisation does with an entry that is not left out. */
export function actionText(action: SyncActionItem): string {
  return `compare.action.${action}`;
}

/** A file's size and time, as one side has it. */
export function fileText(file: SideFileItem | null, locale: string): string {
  if (file === null) return "";
  const size = sizeText(file.size, locale);
  return file.modified == null ? size : `${size} · ${dateText(file.modified, locale)}`;
}

/** Whether the choice made leaves anything to do. */
export function hasWork(review: ReviewItem): boolean {
  return review.foldersMade + review.copied + review.replaced + review.deleted > 0;
}

/** What the synchronisation does in all, as a sentence; `null` before a direction is chosen. */
export function planText(review: ReviewItem, locale: string): Text | null {
  if (review.direction === null) return null;
  if (!hasWork(review)) return { key: "compare.plan.nothing", values: {} };
  const number = (n: number) => n.toLocaleString(locale);
  return {
    key: review.deletes ? "compare.plan.withDeletions" : "compare.plan.copies",
    values: {
      folders: number(review.foldersMade),
      copied: number(review.copied),
      replaced: number(review.replaced),
      deleted: number(review.deleted),
      bytes: sizeText(review.bytes, locale),
    },
  };
}

/** The direction as the segmented control holds it: `""` until the person chooses. */
export type DirectionChoice = SyncDirectionItem | "";
