// The tabs' logic that needs no window (SSH-23, WORK-1, TERM-5): their labels, the title a
// server sets made safe, the window's title, reordering, and when closing asks first.
import type { SessionStateItem } from "./bindings";
import { sessionOf, type Tab, type Tabs } from "./connections.ts";
import { followers, leaderOf } from "./panes.ts";

/** The longest label a server's title becomes, in characters. */
export const REMOTE_TITLE_MAX = 60;

/** A title a server set, as text a tab can show: no control characters (C0, C1, DEL), spaces
 *  collapsed, cut to `REMOTE_TITLE_MAX` with an ellipsis; `null` when nothing is left. It is
 *  only ever a tab's label, never the window's title. */
export function remoteLabel(title: string): string | null {
  const plain = title.replace(/[\u0000-\u001f\u007f-\u009f]/g, " ").replace(/\s+/g, " ").trim();
  if (plain === "") return null;
  const chars = [...plain];
  return chars.length > REMOTE_TITLE_MAX ? `${chars.slice(0, REMOTE_TITLE_MAX - 1).join("")}…` : plain;
}

/** What a tab is called: the person's name for it, else the server's title when the settings
 *  allow it, else the connection's name. */
export function tabLabel(tab: Tab, remoteTitles: boolean): string {
  return tab.customName ?? (remoteTitles ? tab.remoteTitle : null) ?? tab.name;
}

/** The window's title for the tab in front, from the settings' pattern: `{name}`, `{user}` and
 *  `{host}` are the server's own configuration, never anything a server sent. With no tab, or
 *  a pattern that leaves nothing, the app's name. */
export function windowTitle(pattern: string, tab: Tab | undefined, appName: string): string {
  if (!tab) return appName;
  const title = pattern
    .replaceAll("{name}", tab.name)
    .replaceAll("{user}", tab.user ?? "")
    .replaceAll("{host}", tab.host)
    .trim();
  return title === "" ? appName : title;
}

export function renamed(tabs: Tabs, id: number, name: string): Tabs {
  const trimmed = name.trim();
  return {
    ...tabs,
    tabs: tabs.tabs.map((tab) => (tab.id === id ? { ...tab, customName: trimmed === "" ? null : trimmed } : tab)),
  };
}

export function withRemoteTitle(tabs: Tabs, session: number, title: string): Tabs {
  const label = remoteLabel(title);
  return {
    ...tabs,
    tabs: tabs.tabs.map((tab) => (sessionOf(tab) === session ? { ...tab, remoteTitle: label } : tab)),
  };
}

/** Tab `id` moved to position `to` (counted after it is taken out). */
export function moved(tabs: Tabs, id: number, to: number): Tabs {
  const from = tabs.tabs.findIndex((tab) => tab.id === id);
  if (from < 0) return tabs;
  const rest = tabs.tabs.filter((tab) => tab.id !== id);
  // Only among the strip's tabs: the panes that are not leaders stay after them.
  const strip = rest.filter((tab) => !followers(tabs.groups).has(tab.id)).length;
  const at = Math.max(0, Math.min(to, strip));
  const tab = tabs.tabs[from] as Tab;
  return { ...tabs, tabs: [...rest.slice(0, at), tab, ...rest.slice(at)] };
}

/** The tab after or before the active one, going round. */
export function cycled(tabs: Tabs, step: 1 | -1): Tabs {
  const strip = tabs.tabs.filter((tab) => !followers(tabs.groups).has(tab.id));
  const index = strip.findIndex((tab) => tab.id === tabs.active);
  if (index < 0 || strip.length === 0) return tabs;
  const next = strip[(index + step + strip.length) % strip.length];
  return next ? { ...tabs, active: next.id } : tabs;
}

/** Whether a session in this state is live: closing it ends something the person has. */
export function isLive(state: SessionStateItem | undefined): boolean {
  return state !== undefined && (state.state === "connecting" || state.state === "connected");
}

/** Whether closing these tabs asks first, as the settings say: whenever a live session would
 *  close, or only when two or more would. A tab still opening its session counts as live. */
export function asksBeforeClosing(
  question: "liveSession" | "several",
  closing: readonly Tab[],
  states: ReadonlyMap<number, SessionStateItem>,
): { readonly ask: boolean; readonly live: number } {
  const live = closing.filter((tab) => {
    const session = sessionOf(tab);
    return tab.session.kind === "opening" || (session !== null && isLive(states.get(session)));
  }).length;
  switch (question) {
    case "liveSession":
      return { ask: live >= 1, live };
    case "several":
      return { ask: live >= 2, live };
    default: {
      const unknown: never = question;
      return unknown;
    }
  }
}

/** Whether a session ended cleanly, on its own: its program exited with status 0. */
export function endedCleanly(state: SessionStateItem): boolean {
  return state.state === "disconnected" && state.reason.kind === "ended" && state.reason.exit_status === 0;
}

/** The pane a session's new state closes, as the settings say (SSH-263): with the option on, a
 *  clean end closes the pane of that session; the tab goes with its last pane (`closed`).
 *  `null` when nothing closes: the option is off, the session is still live, or it failed, was
 *  lost or exited with a status other than 0, so its pane stays with the reason. */
export function paneClosedOnEnd(
  tabs: Tabs,
  session: number,
  state: SessionStateItem,
  closeOnCleanExit: boolean,
): number | null {
  if (!closeOnCleanExit || !endedCleanly(state)) return null;
  return tabOfSession(tabs, session)?.id ?? null;
}

/** A copy of a tab, as tab `id`, for another session to the same connection: its name, host
 *  and user, not the person's name for it nor the server's title. */
export function duplicated(tabs: Tabs, of: Tab, id: number): Tabs {
  const session = of.session.kind === "noTerminal" ? of.session : { kind: "opening" as const };
  const tab: Tab = { ...of, id, session, customName: null, remoteTitle: null };
  // After the strip's tab it copies: a pane of a split tab is copied after its leader.
  const leader = leaderOf(tabs.groups, of.id);
  const index = tabs.tabs.findIndex((candidate) => candidate.id === leader);
  const at = index < 0 ? tabs.tabs.length : index + 1;
  return { ...tabs, tabs: [...tabs.tabs.slice(0, at), tab, ...tabs.tabs.slice(at)], active: id };
}

/** The tab of a session. */
export function tabOfSession(tabs: Tabs, session: number): Tab | undefined {
  return tabs.tabs.find((tab) => sessionOf(tab) === session);
}
