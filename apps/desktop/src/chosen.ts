// Several servers chosen in the tree (SSH-230), the parts that need no window: Ctrl+click
// (⌘ on macOS) or Ctrl+Space adds a server or takes it away, Shift+click or Shift with the arrows
// chooses every server from the anchor to the row, and the servers chosen open together from
// their menu. The row in focus stays the tree's selection for everything else (Enter, F2,
// Delete, dragging, a server's own menu). What is chosen lives in the page only: it is never
// written anywhere.
import { type Connection, keyText } from "./connections.ts";
import type { Row } from "./tree.ts";

/** The servers chosen, by `keyText`, and the server a range starts from. With none chosen the
 *  tree has one selection: the row in focus. */
export type Chosen = { readonly keys: ReadonlySet<string>; readonly anchor: string | null };

export const NOTHING_CHOSEN: Chosen = { keys: new Set(), anchor: null };

/** How a click or a key moved through the tree:
 *  - `only`: to the row alone, nothing else chosen (a plain click or arrow);
 *  - `toggle`: the row's server added or taken away (Ctrl+click, Ctrl+Space);
 *  - `range`: every server from the anchor to the row (Shift+click, Shift with an arrow);
 *  - `move`: the focus to the row, what is chosen kept (Ctrl with an arrow). */
export type Choosing = "only" | "toggle" | "range" | "move";

function serverKey(row: Row | undefined): string | null {
  return row?.kind === "server" ? keyText(row.connection.key) : null;
}

/** What is chosen with nothing chosen yet: the server in focus, if the focus is on one. */
function startingFrom(chosen: Chosen, current: Row | undefined): ReadonlySet<string> {
  if (chosen.keys.size > 0) return chosen.keys;
  const key = serverKey(current);
  return key === null ? new Set() : new Set([key]);
}

/** What is chosen after going from the row `current` (`-1`: none) to the row `target` as
 *  `how` says. A folder is never chosen: Ctrl+click on one is a plain click, and a range takes
 *  only the servers between its ends. */
export function chose(chosen: Chosen, rows: readonly Row[], current: number, target: number, how: Choosing): Chosen {
  const to = rows[target];
  switch (how) {
    case "only":
      return { keys: new Set(), anchor: serverKey(to) };
    case "toggle": {
      const key = serverKey(to);
      if (key === null) return { keys: new Set(), anchor: null };
      const keys = new Set(startingFrom(chosen, rows[current]));
      if (keys.has(key)) keys.delete(key);
      else keys.add(key);
      return { keys, anchor: key };
    }
    case "range": {
      const anchorKey = chosen.anchor ?? serverKey(rows[current]);
      const found = anchorKey === null ? -1 : rows.findIndex((row) => serverKey(row) === anchorKey);
      const from = found >= 0 ? found : Math.max(current, 0);
      const [low, high] = from <= target ? [from, target] : [target, from];
      const keys = new Set(rows.slice(low, high + 1).flatMap((row) => serverKey(row) ?? []));
      return { keys, anchor: anchorKey ?? serverKey(rows[from]) };
    }
    case "move":
      return { keys: startingFrom(chosen, rows[current]), anchor: chosen.anchor ?? serverKey(rows[current]) };
    default: {
      const unknown: never = how;
      return unknown;
    }
  }
}

/** Whether a row shows as selected: a chosen server while any is chosen, else the row in
 *  focus (`inFocus`). */
export function showsSelected(row: Row, chosen: Chosen, inFocus: boolean): boolean {
  if (chosen.keys.size === 0) return inFocus;
  const key = serverKey(row);
  return key !== null && chosen.keys.has(key);
}

/** The servers chosen that the tree shows now, in its order. */
export function chosenServers(chosen: Chosen, rows: readonly Row[]): Connection[] {
  return rows.flatMap((row) => (row.kind === "server" && chosen.keys.has(keyText(row.connection.key)) ? [row.connection] : []));
}

/** Whether a menu opened on `row` is the menu of the servers chosen: the row is one of them, and
 *  they are more than one. Otherwise it is the row's own menu, as with nothing chosen. */
export function menuOfChosen(row: Row, chosen: Chosen, rows: readonly Row[]): boolean {
  const key = serverKey(row);
  return key !== null && chosen.keys.has(key) && chosenServers(chosen, rows).length > 1;
}
