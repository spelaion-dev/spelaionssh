// The side panel's notice (SSH-408): what an action there has to say, as information or as what
// failed. The two are never drawn alike (docs/ui-guidelines.md): red and an alert are for a failure.
import type { ClearedItem, FolderMovedItem_Serialize } from "./bindings";

export type NoticeTone = "info" | "failure";

export interface Notice {
  readonly tone: NoticeTone;
  readonly text: string;
}

/** Of what was removed from the paths of new servers: a password the keychain may still hold is a
 *  failure, and so is a notice with one among others. */
export function clearedTone(cleared: readonly ClearedItem[]): NoticeTone {
  return cleared.some((at) => at.password === "mayRemain") ? "failure" : "info";
}

/** Of what did not follow a server that moved or was deleted: agents' access goes off on purpose; a
 *  password the keychain did not move, or did not remove, is a failure. */
export function notFollowedTone(moved: Pick<FolderMovedItem_Serialize, "passwordsLost" | "passwordsLeft">): NoticeTone {
  return moved.passwordsLost.length > 0 || moved.passwordsLeft.length > 0 ? "failure" : "info";
}
