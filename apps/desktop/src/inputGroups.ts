// Choosing who is in an input group from the window (SSH-43, WORK-4, ADR-009): the parts that
// need no window. The core holds the groups and writes what is typed in one member to every
// member; the page reads them (`inputGroups`), marks every member (`groupMark`) and only chooses
// who joins and who leaves.

import type { InputGroupItem } from "./bindings";
import type { ConnectionKey } from "./connections";

/** The group `session` is in, if any: a session is in at most one. */
export function groupOf(groups: readonly InputGroupItem[], session: number | null): InputGroupItem | null {
  if (session === null) return null;
  return groups.find((group) => group.members.includes(session)) ?? null;
}

/** The sessions a folder's "open sessions" means: those opened on a connection in the folder
 *  `path` of the layer `team` (`null` for the personal one) or under it, in the order given. */
export function sessionsInFolder(
  connections: ReadonlyMap<number, ConnectionKey | null>,
  sessions: Iterable<number>,
  team: string | null,
  path: string,
): number[] {
  const inside: number[] = [];
  for (const session of sessions) {
    const key = connections.get(session);
    if (!key || (key.folder ?? null) !== team) continue;
    if (path === "" || key.id.startsWith(`${path}/`)) inside.push(session);
  }
  return inside;
}

/** Whether the folder `path` of the layer `team` holds, at any depth, a connection with a
 *  connected session: `connected` holds each one's `keyText`. */
export function folderHasConnected(connected: ReadonlySet<string>, team: string | null, path: string): boolean {
  for (const text of connected) {
    const [folder = "", id = ""] = text.split("\u0000");
    if (folder !== (team ?? "")) continue;
    if (path === "" || id.startsWith(`${path}/`)) return true;
  }
  return false;
}

/**
 * Keeps a window on the core's input groups. The core announces that a group changed, not what
 * it holds now, so each announcement reads them again. Returns what reads them: call it when
 * the window opens, once its listener has registered, and at each announcement.
 *
 * The answer of the latest read wins: replies can arrive out of order, and an older one would
 * put back groups that have changed since.
 *
 * A window reads them when it opens, before it listens, and a group made in between (in another
 * window, while this one opened) is announced to nobody here: the read once the listener has
 * registered is what shows it.
 */
export function followGroups(
  read: () => Promise<readonly InputGroupItem[] | null>,
  apply: (groups: readonly InputGroupItem[]) => void,
): () => void {
  let asked = 0;
  return () => {
    asked += 1;
    const mine = asked;
    void read().then((groups) => {
      if (groups !== null && mine === asked) apply(groups);
    });
  };
}

/** Who of `sessions` joins the group `group` (`null`: a new one), in order: the first makes a
 *  new group. Sessions already in the group are left out, and so is a repeated one. */
export function joinOrder(groups: readonly InputGroupItem[], sessions: readonly number[], group: number | null): number[] {
  const members = group === null ? [] : (groups.find((candidate) => candidate.group === group)?.members ?? []);
  const order: number[] = [];
  for (const session of sessions) {
    if (!members.includes(session) && !order.includes(session)) order.push(session);
  }
  return order;
}
