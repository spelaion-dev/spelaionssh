// The transfers panel's logic that needs no window (SSH-55, FILE-4): a transfer's state as
// text, its progress and speed, what can be done to it, and the queue kept as the core says.
// The core runs every transfer; the page only shows its state and asks for changes.
import type { SyncProblemItem, TransferItem_Serialize, TransferStateItem_Serialize } from "./bindings";
import { sizeText } from "./explorer.ts";

export type Transfer = TransferItem_Serialize;
export type TransferState = TransferStateItem_Serialize;

/** A text with its translation key and values. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

/** Where a transfer goes from and to: its row's line, and the tooltip that reads it whole. */
export function routeText(transfer: Pick<Transfer, "direction" | "connection" | "remote" | "local">): Text {
  const values = { server: transfer.connection.id, remote: transfer.remote, local: transfer.local };
  switch (transfer.direction) {
    case "download":
      return { key: "transfers.downloadRoute", values };
    case "upload":
      return { key: "transfers.uploadRoute", values };
    default: {
      const unknown: never = transfer.direction;
      return unknown;
    }
  }
}

/** The state as a sentence: never only a color or a bar. */
export function stateText(state: TransferState, locale: string): Text {
  switch (state.kind) {
    case "queued":
      switch (state.waiting.kind) {
        case "inLine":
          return { key: "transfers.state.queued", values: {} };
        case "noFreeSession":
          return { key: "transfers.state.noFreeSession", values: { message: state.waiting.message } };
        default: {
          const unknown: never = state.waiting;
          return unknown;
        }
      }
    case "running":
      return state.total === null
        ? { key: "transfers.state.runningNoTotal", values: { done: sizeText(state.done, locale), speed: speedText(state.bytesPerSecond, locale) } }
        : {
            key: "transfers.state.running",
            values: { done: sizeText(state.done, locale), total: sizeText(state.total, locale), speed: speedText(state.bytesPerSecond, locale) },
          };
    case "paused":
      return state.total === null
        ? { key: "transfers.state.pausedNoTotal", values: { done: sizeText(state.done, locale) } }
        : { key: "transfers.state.paused", values: { done: sizeText(state.done, locale), total: sizeText(state.total, locale) } };
    case "done":
      if (state.sync !== null) {
        const { deleted, skipped, timesNotKept } = state.sync;
        const values = { files: state.files.toLocaleString(locale), deleted: deleted.toLocaleString(locale), bytes: sizeText(state.bytes, locale) };
        return skipped + timesNotKept === 0
          ? { key: "transfers.state.syncDone", values }
          : {
              key: "transfers.state.syncDoneInPart",
              values: { ...values, skipped: skipped.toLocaleString(locale), times: timesNotKept.toLocaleString(locale) },
            };
      }
      // A file is one; a folder says how many files it had.
      return state.files === 1
        ? { key: "transfers.state.done", values: { bytes: sizeText(state.bytes, locale) } }
        : { key: "transfers.state.doneFiles", values: { bytes: sizeText(state.bytes, locale), files: state.files.toLocaleString(locale) } };
    case "failed":
      switch (state.failure.kind) {
        case "connectionLost":
          return { key: "transfers.state.connectionLost", values: { path: state.failure.path, server: state.failure.server } };
        case "channelClosed":
          return { key: "transfers.state.channelClosed", values: { path: state.failure.path, server: state.failure.server } };
        case "syncInPart":
          return { key: "transfers.state.syncInPart", values: { failed: state.failure.failed.toLocaleString(locale) } };
        case "updateInstalling":
          return { key: "transfers.state.updateInstalling", values: {} };
        case "other":
          return { key: "transfers.state.failed", values: { message: state.failure.message } };
        default: {
          const unknown: never = state.failure;
          return unknown;
        }
      }
    case "cancelled":
      return { key: "transfers.state.cancelled", values: {} };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** Whether a synchronisation left entries it did not do as listed, which the panel shows when
 *  asked. */
export function hasProblems(state: TransferState): boolean {
  if (state.kind === "done") return state.sync !== null && state.sync.skipped + state.sync.timesNotKept > 0;
  return state.kind === "failed" && state.failure.kind === "syncInPart";
}

/** An entry a synchronisation did not do as listed, as a sentence. */
export function problemText(problem: SyncProblemItem): Text {
  switch (problem.what.kind) {
    case "changed":
    case "notEmpty":
    case "timeNotKept":
      return { key: `transfers.problem.${problem.what.kind}`, values: { path: problem.path } };
    case "failed":
      return { key: "transfers.problem.failed", values: { path: problem.path, message: problem.what.message } };
    default: {
      const unknown: never = problem.what;
      return unknown;
    }
  }
}

/** Bytes a second as people read it. */
export function speedText(bytesPerSecond: number, locale: string): string {
  return `${sizeText(bytesPerSecond, locale)}/s`;
}

/** How much is done, from 0 to 1, when it is known: never an invented percentage. */
export function progress(state: TransferState): number | null {
  switch (state.kind) {
    case "running":
    case "paused":
      if (state.total === null) return null;
      return state.total === 0 ? 1 : Math.min(1, state.done / state.total);
    case "done":
      return 1;
    case "queued":
    case "failed":
    case "cancelled":
      return null;
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** What the panel offers for a transfer in this state. Retry is the core's resume of a
 *  failed one, from what is already there. */
export type Actions = { readonly pause: boolean; readonly resume: boolean; readonly retry: boolean; readonly cancel: boolean };

export function actions(state: TransferState): Actions {
  switch (state.kind) {
    case "queued":
    case "running":
      return { pause: true, resume: false, retry: false, cancel: true };
    case "paused":
      return { pause: false, resume: true, retry: false, cancel: true };
    case "failed":
      return { pause: false, resume: false, retry: true, cancel: false };
    case "done":
    case "cancelled":
      return { pause: false, resume: false, retry: false, cancel: false };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** Whether the transfer is over: done, failed or cancelled. Clearing forgets these. */
export function isFinished(state: TransferState): boolean {
  return state.kind === "done" || state.kind === "failed" || state.kind === "cancelled";
}

/** How many still have work to do: the activity bar's count. */
export function activeCount(list: readonly Transfer[]): number {
  return list.filter((transfer) => !isFinished(transfer.state) && transfer.state.kind !== "paused").length;
}

/** The queue with a change the core announced; `null` when the transfer is not listed yet, and
 *  the queue must be listed again. */
export function withChange<S, T extends { readonly id: number; readonly state: S }>(list: readonly T[], id: number, state: S): T[] | null {
  const index = list.findIndex((item) => item.id === id);
  if (index < 0) return null;
  return list.map((item, at) => (at === index ? { ...item, state } : item));
}

/** The last part of a path, `/` or `\` separated: what the panel names a transfer by. */
export function baseName(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const at = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  return at < 0 ? trimmed || path : trimmed.slice(at + 1);
}

/** The queue as a window keeps it, from listings and announced changes that may cross (SSH-55).
 *  A change to a transfer it has not listed asks for a listing; only the answer to the latest
 *  listing asked is kept, and the changes announced while it was out are applied to it again,
 *  in order, so an answer never brings back an older state. */
export class QueueKeeper<T extends { readonly id: number; readonly state: unknown } = Transfer> {
  list: readonly T[] = [];
  private asked = 0;
  private meanwhile: Array<readonly [number, T["state"]]> | null = null;

  /** A listing goes out: its number, for its answer. */
  asking(): number {
    this.meanwhile = this.meanwhile ?? [];
    this.asked += 1;
    return this.asked;
  }

  /** A listing answered: whether the list changed (an older listing's answer is dropped). */
  answered(listing: number, transfers: readonly T[]): boolean {
    if (listing !== this.asked) return false;
    let next = transfers;
    for (const [id, state] of this.meanwhile ?? []) next = withChange<T["state"], T>(next, id, state) ?? next;
    this.meanwhile = null;
    this.list = next;
    return true;
  }

  /** A change the core announced: `"list"` when the queue must be listed again, else
   *  `"changed"`. */
  changed(id: number, state: T["state"]): "list" | "changed" {
    this.meanwhile?.push([id, state]);
    const next = withChange<T["state"], T>(this.list, id, state);
    if (next === null) return "list";
    this.list = next;
    return "changed";
  }
}

/**
 * Keeps a window on a queue of the core's (transfers, forwards, tools), with a `QueueKeeper`:
 * listed once every listener of `listen` has registered, since a change made before that was
 * announced to nobody here, and again when the keeper asks or the queue was cleared.
 *
 * `read` gives `undefined` when the core refuses, which changes nothing. Each of `listen`'s
 * resolves to what stops it. Returns what stops following.
 */
export function followQueue<T extends { readonly id: number; readonly state: unknown }>(
  listen: (changed: (id: number, state: T["state"]) => void, cleared: () => void) => readonly Promise<() => void>[],
  read: () => Promise<readonly T[] | undefined>,
  apply: (list: readonly T[]) => void,
): () => void {
  let live = true;
  const keeper = new QueueKeeper<T>();
  const list = () => {
    const listing = keeper.asking();
    void read().then((queue) => {
      if (live && queue !== undefined && keeper.answered(listing, queue)) apply(keeper.list);
    });
  };
  const listening = listen((id, state) => {
    if (!live) return;
    if (keeper.changed(id, state) === "list") list();
    else apply(keeper.list);
  }, list);
  void Promise.all(listening).then(() => {
    if (live) list();
  });
  return () => {
    live = false;
    for (const one of listening) void one.then((stop) => stop());
  };
}

/** What a transfer an explorer queued changes when it ends: the server's folder (an upload), this
 *  machine's (a download), or either (a synchronisation). */
export type OwnKind = "upload" | "download" | "sync";

/** The transfers an explorer queued, and when what they changed is to be listed again: once an
 *  upload or a download is done, and once a synchronisation stops, done or not, since it may have
 *  changed either side by then.
 *
 *  A transfer's number comes with the reply to queueing it, and its changes as events, which
 *  travel apart: a short one can end before its number is known. So one that ended without being
 *  known as this explorer's is remembered, for `queued` to find. */
export class OwnTransfers {
  private readonly kinds = new Map<number, OwnKind>();
  private readonly endedUnknown = new Map<number, TransferState>();

  /** This explorer queued `id`: what to list again now, when it has ended already. */
  queued(id: number, kind: OwnKind): OwnKind | null {
    this.kinds.set(id, kind);
    const state = this.endedUnknown.get(id);
    this.endedUnknown.delete(id);
    return state === undefined ? null : this.changed(id, state);
  }

  /** The core announced a transfer's state, of any explorer: what to list again. */
  changed(id: number, state: TransferState): OwnKind | null {
    const kind = this.kinds.get(id);
    if (kind === undefined) {
      if (isFinished(state)) this.endedUnknown.set(id, state);
      else this.endedUnknown.delete(id);
      return null;
    }
    if (kind === "sync" ? !isFinished(state) : state.kind !== "done") return null;
    // A failed one may be tried again.
    if (state.kind !== "failed") this.kinds.delete(id);
    return kind;
  }
}
