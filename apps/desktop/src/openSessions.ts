// How a window follows the core's open sessions: the list once it listens, then every change
// the core announces (SSH-289). No window needed, so it is tested in scripts/.
import type { SessionEvent_Serialize, SessionIdItem, SessionItem_Serialize } from "./bindings";

/** A part of a session that the core's list gives and that an event can change. */
export type SessionPart = "state" | "connection" | "legacy" | "notices" | "exchanges" | "offers" | "figures";

/** Whether an event about `part` of session `session` was heard while the list was on its way. */
export type Heard = (session: SessionIdItem, part: SessionPart) => boolean;

const EVERY_PART: readonly SessionPart[] = ["state", "connection", "legacy", "notices", "exchanges", "offers", "figures"];

/** The session `event` is about and which parts of it the event tells; `null` when it tells
 *  none of what the list gives. */
export function partsTold(event: SessionEvent_Serialize): { readonly session: SessionIdItem; readonly parts: readonly SessionPart[] } | null {
  switch (event.event) {
    case "opened":
      return { session: event.session.session, parts: ["state", "connection"] };
    case "changed":
      return { session: event.session, parts: ["state"] };
    case "legacyAlgorithms":
      return { session: event.session, parts: ["legacy"] };
    case "notices":
      return { session: event.session, parts: ["notices"] };
    case "keyExchanges":
      return { session: event.session, parts: ["exchanges"] };
    case "hostKeyOffers":
      return { session: event.session, parts: ["offers"] };
    case "serverFigures":
      return { session: event.session, parts: ["figures"] };
    case "removed":
      return { session: event.session, parts: EVERY_PART };
    case "onConnection":
    case "groupChanged":
    case "secretNotSaved":
    case "sessionLogFailed":
    case "logLine":
      return null;
    default: {
      const unknown: never = event;
      return unknown;
    }
  }
}

/**
 * Keeps a window on the core's open sessions. Each event is passed to `hear` as it comes. Once
 * `listen` has registered, the sessions are read, and `list` gets them: a change made before
 * that (while the window opened) was announced to nobody here, and the read is what shows it.
 *
 * The read's reply and the events travel apart (an event is script the core runs in the page,
 * a command's reply comes back over the IPC protocol), so the reply can be older than an event
 * heard while it was on its way. `list` is told which parts of which sessions such events
 * changed (`Heard`): the reply's value for those is older, and must put nothing back.
 *
 * `listen` resolves to what stops it. Returns what stops following.
 */
export function followSessions(
  listen: (heard: (event: SessionEvent_Serialize) => void) => Promise<() => void>,
  read: () => Promise<readonly SessionItem_Serialize[] | null>,
  hear: (event: SessionEvent_Serialize) => void,
  list: (sessions: readonly SessionItem_Serialize[], heard: Heard) => void,
): () => void {
  let live = true;
  // What was heard while the read is on its way; `null` before it starts.
  let during: Set<string> | null = null;
  const key = (session: SessionIdItem, part: SessionPart) => `${session}\u0000${part}`;
  const listening = listen((event) => {
    if (!live) return;
    const told = partsTold(event);
    if (told !== null && during !== null) for (const part of told.parts) during.add(key(told.session, part));
    hear(event);
  });
  void listening.then(async () => {
    const heard = new Set<string>();
    during = heard;
    const sessions = await read();
    if (live && sessions !== null) list(sessions, (session, part) => heard.has(key(session, part)));
  });
  return () => {
    live = false;
    void listening.then((stop) => stop());
  };
}

/**
 * `current` with the value `value` gives for each listed session that it does not have yet and
 * that no event changed while the list was on its way. A value the window has came from an
 * event, newer than the list or as new, and stays. `value` gives `undefined` for a session that
 * has nothing to add. Returns `current` itself when nothing is added.
 */
export function withListed<V>(
  current: ReadonlyMap<SessionIdItem, V>,
  sessions: readonly SessionItem_Serialize[],
  part: SessionPart,
  value: (session: SessionItem_Serialize) => V | undefined,
  heard: Heard,
): ReadonlyMap<SessionIdItem, V> {
  let next: Map<SessionIdItem, V> | null = null;
  for (const session of sessions) {
    if (current.has(session.session) || heard(session.session, part)) continue;
    const found = value(session);
    if (found === undefined) continue;
    next ??= new Map(current);
    next.set(session.session, found);
  }
  return next ?? current;
}
