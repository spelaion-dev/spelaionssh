// Several windows' logic that needs no window (SSH-41, WORK-3, ADR-004): what of a tab moves to
// another window, and the tab it becomes there. A session lives in the core: moving its tab is
// the other window attaching a view and this one dropping its own, never a reconnect.
import type { MovedTab_Serialize } from "./bindings";
import type { Tab } from "./connections";

export type MovedTab = MovedTab_Serialize;

/** What another window needs to show `tab` again, `tellWhenDone` when the person asked to be told
 *  that its session finishes (SSH-307); `null` for a tab with no open session (still opening, or
 *  refused), which stays where it is. */
export function movedOf(tab: Tab, tellWhenDone = false): MovedTab | null {
  if (tab.session.kind !== "open") return null;
  return {
    session: tab.session.session,
    key: tab.key,
    name: tab.name,
    host: tab.host,
    user: tab.user,
    protocol: tab.protocol,
    guardedType: tab.guardedType,
    environment: tab.environment,
    customName: tab.customName,
    remoteTitle: tab.remoteTitle,
    quick: tab.quick,
    container: tab.container,
    pod: tab.pod,
    filesPanel: tab.filesPanel,
    tellWhenDone,
  };
}

/** The tab a moved one becomes in this window, as tab `id`: its session already open. */
export function tabOfMoved(moved: MovedTab, id: number): Tab {
  return {
    kind: "connection",
    id,
    key: moved.key,
    name: moved.name,
    host: moved.host,
    user: moved.user,
    protocol: moved.protocol,
    guardedType: moved.guardedType,
    environment: moved.environment,
    session: { kind: "open", session: moved.session },
    customName: moved.customName,
    remoteTitle: moved.remoteTitle,
    quick: moved.quick,
    container: moved.container ?? null,
    pod: moved.pod ?? null,
    filesPanel: moved.filesPanel,
  };
}

/** Tells the core what `send` sends it, the newest alone and one at a time: two calls at once can
 *  be heard in either order, and the older one would stay. What is as it was is not sent again. */
export function newestOnly<T>(send: (value: T) => Promise<unknown>): (value: T) => void {
  let sent = "";
  let next: { readonly value: T; readonly text: string } | null = null;
  let sending = false;
  const go = async () => {
    sending = true;
    while (next !== null) {
      const { value, text } = next;
      next = null;
      if (text === sent) continue;
      sent = text;
      // One that failed is not sent again until something changes.
      await send(value).catch(() => undefined);
    }
    sending = false;
  };
  return (value) => {
    next = { value, text: JSON.stringify(value) };
    if (!sending) void go();
  };
}

/** Whether a pointer released at (`x`, `y`) of a window `width` by `height` is outside it: a
 *  tab dropped there goes to a new window. */
export function outsideWindow(x: number, y: number, width: number, height: number): boolean {
  return x < 0 || y < 0 || x >= width || y >= height;
}
