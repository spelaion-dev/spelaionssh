// The command bar's logic that needs no window (SSH-44, WORK-5): which sessions it offers and
// how each is named, which of the chosen ones are still there, and walking its history. The
// core sends the line and decides who must be asked first; nothing here sends anything.
import type { SessionItem_Serialize } from "./bindings";

/** A session the bar offers: its id, the name shown (numbered when another has the same), and
 *  whether it is connected now (one that is not is skipped). */
export type Target = { readonly session: number; readonly label: string; readonly connected: boolean };

/** The sessions the bar offers, in the order they opened: a container's logs take no input and
 *  a closed session is gone, so they are left out. Two sessions with the same name are told
 *  apart by a number, in order. */
export function targetsOf(sessions: readonly SessionItem_Serialize[]): Target[] {
  const offered = sessions
    .filter((session) => session.kind !== "containerLogs" && session.state.state !== "closed")
    .sort((a, b) => a.session - b.session);
  const count = new Map<string, number>();
  for (const session of offered) count.set(session.name, (count.get(session.name) ?? 0) + 1);
  const seen = new Map<string, number>();
  return offered.map((session) => {
    const nth = (seen.get(session.name) ?? 0) + 1;
    seen.set(session.name, nth);
    return {
      session: session.session,
      label: (count.get(session.name) ?? 0) > 1 ? `${session.name} #${nth}` : session.name,
      connected: session.state.state === "connected",
    };
  });
}

/** The chosen sessions that are still offered: one that closed is no longer chosen. */
export function stillChosen(chosen: ReadonlySet<number>, targets: readonly Target[]): Set<number> {
  return new Set(targets.filter((target) => chosen.has(target.session)).map((target) => target.session));
}

/** The chosen sessions in the order the bar lists them, as the line is sent to them. */
export function chosenInOrder(chosen: ReadonlySet<number>, targets: readonly Target[]): number[] {
  return targets.filter((target) => chosen.has(target.session)).map((target) => target.session);
}

/** Where the person is in the history: `null` on the line being typed, else an index into it. */
export type HistoryPlace = number | null;

/** One step through `history` (the newest last) from `place`: `up` goes to older lines, `down`
 *  to newer ones and, past the newest, back to the line being typed (`null`). */
export function historyStep(history: readonly string[], place: HistoryPlace, direction: "up" | "down"): HistoryPlace {
  if (history.length === 0) return null;
  if (direction === "up") return place === null ? history.length - 1 : Math.max(0, place - 1);
  if (place === null) return null;
  return place + 1 >= history.length ? null : place + 1;
}

/** The names of `sessions`, as the bar shows them, in that order; an id it does not offer any
 *  more is left out. */
export function labelsOf(sessions: readonly number[], targets: readonly Target[]): string[] {
  return sessions.flatMap((session) => targets.find((target) => target.session === session)?.label ?? []);
}
