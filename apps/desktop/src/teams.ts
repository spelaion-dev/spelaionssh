// The team folders' logic that needs no window (SSH-84, TEAM-6, ADR-014): what a group of the
// tree says of its trust, and how a review's items read. Whether a folder is trusted, what
// changed and what accepting records are the configuration's: the page shows what it is given
// and sends back what the person was shown.
import type { FieldChangeItem, ReviewItemView_Serialize, TeamFolderItem } from "./bindings";

export type ReviewItem = ReviewItemView_Serialize;

/** What a team folder's group asks of the person, if anything. */
export type TeamNeed =
  | { readonly kind: "none" }
  | { readonly kind: "trust" }
  | { readonly kind: "review"; readonly changes: number };

export function teamNeed(team: TeamFolderItem): TeamNeed {
  const trust = team.trust;
  switch (trust.kind) {
    case "untrusted":
      return { kind: "trust" };
    case "trusted":
      return trust.changes === 0 ? { kind: "none" } : { kind: "review", changes: trust.changes };
    default: {
      const unknown: never = trust;
      return unknown;
    }
  }
}

/** Whether an item is new, gone or changed: new when no field was there before, gone when none
 *  is there now. */
export type ItemState = "new" | "gone" | "changed";

export function itemState(item: ReviewItem): ItemState {
  if (item.changes.every((change) => change.before === null)) return "new";
  if (item.changes.every((change) => change.after === null)) return "gone";
  return "changed";
}

/** A change's field without its file, which the item's heading already says (`host` for
 *  `servers/web.toml: host`); `""` for a change of the whole file. */
export function fieldName(item: ReviewItem, change: FieldChangeItem): string {
  const prefix = `${item.file}: `;
  return change.field.startsWith(prefix) ? change.field.slice(prefix.length) : "";
}
