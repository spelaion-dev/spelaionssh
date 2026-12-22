// What a window tells the person about the sessions they are not looking at (SSH-307, TERM-15),
// with no window: "tell me when it finishes", asked of one session and answered once, and, as a
// setting, a connection lost out of view. Each session's `Tell` is a mark on its tab. It holds
// only which of these it was: never the session's output, nor what ran in it.
import type { SessionStateItem } from "./bindings";
import { sessionOf, type Tabs } from "./connections.ts";
import type { Finish } from "./finish.ts";
import { focusedOf, panesOf } from "./panes.ts";

/** What there is to tell: its work finished or went quiet, or its connection was lost. */
export type Told = Finish | "lost";

export type Tell =
  /** The person asked to be told when it finishes. */
  | { readonly kind: "watching" }
  /** It happened while they were not looking, and they have not looked since. */
  | { readonly kind: "told"; readonly what: Told };

/** Each session's, by session; one with nothing asked nor told is not there. */
export type Tells = ReadonlyMap<number, Tell>;

export function isWatched(tells: Tells, session: number): boolean {
  return tells.get(session)?.kind === "watching";
}

/** Asked to tell when `session` finishes, or no longer. */
export function withWatch(tells: Tells, session: number, on: boolean): Tells {
  if (on === isWatched(tells, session)) return tells;
  return on ? new Map(tells).set(session, { kind: "watching" }) : without(tells, [session]);
}

export function without(tells: Tells, sessions: Iterable<number>): Tells {
  const next = new Map(tells);
  for (const session of sessions) next.delete(session);
  return next.size === tells.size ? tells : next;
}

/** `what` happened in `session`: its tab is marked, unless the person is looking at it. The
 *  watch it answers is over either way. */
export function withTold(tells: Tells, session: number, what: Told, inView: boolean): Tells {
  return inView ? without(tells, [session]) : new Map(tells).set(session, { kind: "told", what });
}

/** What a session's new state tells: a watched one that ended has finished; a connection lost is
 *  told when the session is watched, and otherwise only if the settings say so. */
export function toldByState(state: SessionStateItem, watched: boolean, tellLost: boolean): Told | null {
  switch (state.state) {
    case "disconnected":
      switch (state.reason.kind) {
        case "lost":
          return watched || tellLost ? "lost" : null;
        case "ended":
        case "containerEnded":
          return watched ? "finished" : null;
        default: {
          const unknown: never = state.reason;
          return unknown;
        }
      }
    // It never connected, or is trying again: nothing the person left running.
    case "failed":
    case "connecting":
    case "connected":
    case "closed":
      return null;
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The person looked at `sessions`: what was told about them is taken down. A watch goes on. */
export function seen(tells: Tells, sessions: ReadonlySet<number>): Tells {
  return without(
    tells,
    [...sessions].filter((session) => tells.get(session)?.kind === "told"),
  );
}

/** The sessions the person has in front of them: every pane shown of the tab in front, or only
 *  the one that fills it. None while the window is not in front, or a page covers its tabs. */
export function sessionsInView(tabs: Tabs, windowInFront: boolean): ReadonlySet<number> {
  if (!windowInFront || tabs.active === null) return new Set();
  const zoomed = tabs.groups.get(tabs.active)?.zoomed === true;
  const shown = zoomed ? [focusedOf(tabs.groups, tabs.active)] : panesOf(tabs.groups, tabs.active);
  return new Set(
    tabs.tabs.flatMap((tab) => {
      const session = shown.includes(tab.id) ? sessionOf(tab) : null;
      return session === null ? [] : [session];
    }),
  );
}

const WEIGHT: Readonly<Record<Told, number>> = { quiet: 1, finished: 2, lost: 3 };

/** The one mark of a tab whose panes hold `sessions`: the gravest thing told, else that one of
 *  them is watched. */
export function tabTell(tells: Tells, sessions: readonly number[]): Tell | null {
  let mark: Tell | null = null;
  for (const session of sessions) {
    const tell = tells.get(session);
    if (tell === undefined) continue;
    if (mark === null || weight(tell) > weight(mark)) mark = tell;
  }
  return mark;
}

function weight(tell: Tell): number {
  return tell.kind === "told" ? WEIGHT[tell.what] : 0;
}
