// The command runner's logic that needs no window (SSH-139, WORK-11): which servers it can run
// on, which a folder holds, what the filter shows, and the words of a server's state. Every
// check that matters is the core's: it plans each server's line, refuses what the person did
// not confirm and runs the commands.
import type { TFunction } from "i18next";
import type { ExitItem, NotReachedItem, PlanRefusal, ServerStateItem } from "./bindings";
import { type Connection, type ConnectionKey, displayName, errorDetail, keyText } from "./connections.ts";
import { snippetLineSaid } from "./reasons.ts";
import { failureText, type StateText, sayText } from "./sessionState.ts";
import { valueRefusalText } from "./snippets.ts";

/** A server the runner can offer: an SSH server whose file loads. */
export type Candidate = { readonly key: ConnectionKey; readonly name: string; readonly detail: string };

/** The servers the runner offers, in the list's order: SSH servers whose files load. */
export function candidatesOf(connections: readonly Connection[]): Candidate[] {
  const candidates: Candidate[] = [];
  for (const connection of connections) {
    const listing = connection.listing;
    switch (listing.kind) {
      case "server":
        if (listing.protocol === "ssh") {
          candidates.push({ key: connection.key, name: displayName(connection), detail: listing.host });
        }
        break;
      case "broken":
      case "unreachable":
        break;
      default: {
        const unknown: never = listing;
        return unknown;
      }
    }
  }
  return candidates;
}

/** The keys of the candidates in the folder `path` of the layer `team` (`null`: personal), at
 *  any depth. */
export function inFolder(candidates: readonly Candidate[], team: string | null, path: string): string[] {
  return candidates
    .filter(({ key }) => (key.folder ?? null) === team && (path === "" || key.id.startsWith(`${path}/`)))
    .map(({ key }) => keyText(key));
}

/** The candidates whose name, id or host has every word of `filter`, case ignored. */
export function shown(candidates: readonly Candidate[], filter: string): Candidate[] {
  const words = filter.toLowerCase().split(/\s+/).filter(Boolean);
  if (words.length === 0) return [...candidates];
  return candidates.filter((candidate) => {
    const text = `${candidate.name} ${candidate.key.id} ${candidate.detail}`.toLowerCase();
    return words.every((word) => text.includes(word));
  });
}

/** The keys ticked, in the list's order. */
export function tickedInOrder(candidates: readonly Candidate[], ticked: ReadonlySet<string>): ConnectionKey[] {
  return candidates.filter(({ key }) => ticked.has(keyText(key))).map(({ key }) => key);
}

/** The text of a refusal, in the person's terms. */
export function planRefusalText(t: TFunction<"shell">, refusal: PlanRefusal): string {
  switch (refusal.kind) {
    case "noServers":
      return t("shell:runner.noServers");
    case "refused":
      return t("shell:runner.refused", {
        refused: refusal.servers.map((one) => valueRefusalText(t, one.name, one.field, one.reason)).join(" "),
      });
    case "invalid":
      return t("shell:runner.invalid", { detail: sayText(t, snippetLineSaid(refusal.problem)) });
    case "controlCharacter":
      return t("shell:runner.controlCharacter", { server: refusal.server });
    case "noValue":
      return t("shell:runner.noValue", { server: refusal.server, variable: `\${server.${refusal.field}}` });
    case "notSsh":
      return t("shell:runner.notSsh", { server: refusal.server });
    case "unknown":
      return t("shell:runner.unknown", { server: refusal.server, detail: sayText(t, errorDetail(refusal.error)) });
    default: {
      const unknown: never = refusal;
      return unknown;
    }
  }
}

/** Why a server's command never started (SSH-246): the core's reason, worded here. What a
 *  server or another program said is shown as it was said. */
export function notReachedSaid(why: NotReachedItem): StateText {
  const key = `runner.notReached.${why.kind}`;
  switch (why.kind) {
    case "notSsh":
      return { key, values: {} };
    case "unresolved":
      return { key, values: {}, lists: { why: [errorDetail(why.error)] } };
    case "unreached":
      return why.said === null || why.said === undefined
        ? { key, values: {}, lists: { why: [failureText(why.failure)] } }
        : { key: `${key}Said`, values: { said: why.said }, lists: { why: [failureText(why.failure)] } };
    case "noFreeSession":
      return { key, values: { detail: why.detail } };
    case "noTerminal":
    case "notStarted":
      return { key, values: {}, lists: { why: [failureText(why.failure)] } };
    default: {
      const unknown: never = why;
      return unknown;
    }
  }
}

function exitText(t: TFunction<"shell">, exit: ExitItem): string {
  switch (exit.kind) {
    case "status":
      return String(exit.code);
    case "signal":
      return t("shell:runner.signal", { signal: exit.signal });
    case "unknown":
      return "—";
    default: {
      const unknown: never = exit;
      return unknown;
    }
  }
}

/** How a row reads in the table: its state, its exit status and how long it took. */
export type RowText = { readonly state: string; readonly exit: string; readonly took: string; readonly failed: boolean };

function seconds(ms: number): string {
  return `${(ms / 1000).toFixed(1)} s`;
}

export function rowText(t: TFunction<"shell">, state: ServerStateItem): RowText {
  switch (state.state) {
    case "waiting":
      return { state: t("shell:runner.waiting"), exit: "", took: "", failed: false };
    case "connecting":
      return { state: t("shell:runner.connecting"), exit: "", took: "", failed: false };
    case "connected":
      return { state: t("shell:runner.connected"), exit: "", took: "", failed: false };
    case "running":
      return { state: t("shell:runner.running"), exit: "", took: "", failed: false };
    case "finished": {
      const ok = state.exit.kind === "status" && state.exit.code === 0 && !state.timedOut;
      const said = state.timedOut ? t("shell:runner.timedOut") : ok ? t("shell:runner.succeeded") : t("shell:runner.failed");
      return {
        state: state.truncated ? `${said} · ${t("shell:runner.cut")}` : said,
        exit: exitText(t, state.exit),
        took: seconds(state.tookMs),
        failed: !ok,
      };
    }
    case "unreachable":
      return { state: t("shell:runner.unreachable", { detail: sayText(t, notReachedSaid(state.why)) }), exit: "", took: "", failed: true };
    case "notRun":
      return { state: t("shell:runner.notRun"), exit: "", took: "", failed: true };
    case "stopped":
      return { state: t("shell:runner.stopped"), exit: "", took: seconds(state.tookMs), failed: true };
    default: {
      const unknown: never = state;
      return unknown;
    }
  }
}

/** The lines of `text` that have `search`, case ignored, with their numbers from 1. */
export function matchingLines(text: string, search: string): { readonly n: number; readonly line: string }[] {
  const needle = search.toLowerCase();
  return text
    .split("\n")
    .map((line, index) => ({ n: index + 1, line }))
    .filter(({ line }) => line.toLowerCase().includes(needle));
}
