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
  | { readonly kind: "review"; readonly changes: number }
  | { readonly kind: "unreachable" };

export function teamNeed(team: TeamFolderItem): TeamNeed {
  const trust = team.trust;
  switch (trust.kind) {
    case "untrusted":
      return { kind: "trust" };
    case "trusted":
      return trust.changes === 0 ? { kind: "none" } : { kind: "review", changes: trust.changes };
    case "unreachable":
      return { kind: "unreachable" };
    default: {
      const unknown: never = trust;
      return unknown;
    }
  }
}

/** Whether the app may save in a team folder (SSH-88): trusted, reachable, and not opened
 *  read-only. The configuration checks it again, and whether the server is as trusted. */
export function canWrite(team: TeamFolderItem): boolean {
  return team.trust.kind === "trusted" && !team.readOnly;
}

/** A place a connection can be saved in: the personal folder (`null`), or a team folder. */
export type Place = { readonly team: string | null; readonly name: string | null };

/** Where a new connection may go: the personal folder first, then every team folder the app
 *  may save in, in the order they were opened. A read-only folder is never one. */
export function savePlaces(teams: readonly TeamFolderItem[]): Place[] {
  return [{ team: null, name: null }, ...teams.filter(canWrite).map((team) => ({ team: team.root, name: team.name }))];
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
