// The MCP agents view's logic (SSH-261, MCP-5): which page of the audit to ask the core for,
// how a page joins the rows already shown, what the status line counts, and how a call's time
// reads. The audit itself is read, filtered and searched by the core (`agent_audit`): this only
// says what to ask and shows what comes back.
import type {
  AgentClusterItem,
  AgentServerItem,
  AgentServersItem,
  AuditEntryItem,
  AuditFilterItem_Deserialize,
  AuditOutcomeItem,
  AuditToolItem,
} from "./bindings";
import { serverKey } from "./agents.ts";

/** How many calls a page shows: the first one, and each "Load more". */
export const AUDIT_PAGE = 200;

export const TOOLS: readonly AuditToolItem[] = [
  "listConnections",
  "runCommand",
  "listDirectory",
  "readFile",
  "writeFile",
  "listContainers",
  "listPods",
  "proposeConnections",
  "answerProposal",
  "openShell",
  "sendInput",
  "readScreen",
  "closeShell",
  "approveInApp",
];

export const OUTCOMES: readonly AuditOutcomeItem[] = ["done", "failed", "refused"];

/** The view's filters, as its fields hold them: `""` for "all". `where` is a server's
 *  (`whereOfServer`) or a cluster entry's (`whereOfCluster`) value in the list. */
export type ActivityFilter = {
  readonly search: string;
  readonly tool: AuditToolItem | "";
  readonly outcome: AuditOutcomeItem | "";
  readonly where: string;
};

export const NO_FILTER: ActivityFilter = { search: "", tool: "", outcome: "", where: "" };

/** The value a server has in the server-or-cluster filter. */
export function whereOfServer(server: AgentServerItem): string {
  return `server:${serverKey(server)}`;
}

/** The value a cluster entry has in the server-or-cluster filter. */
export function whereOfCluster(cluster: AgentClusterItem): string {
  return `cluster:${serverKey(cluster)}`;
}

/** What to ask the core for: the calls `filter` keeps, recorded before `olderThan` (the last
 *  call shown, for "Load more"), one more than a page so the view knows whether there are
 *  more. A server or cluster no longer listed filters by nothing; a search of spaces only is
 *  no search. */
export function auditFilter(
  filter: ActivityFilter,
  listing: Pick<AgentServersItem, "servers" | "clusters">,
  olderThan: number | null,
): AuditFilterItem_Deserialize {
  const server = listing.servers.find((each) => whereOfServer(each) === filter.where) ?? null;
  const cluster = listing.clusters.find((each) => whereOfCluster(each) === filter.where) ?? null;
  const search = filter.search.trim();
  return {
    connection: server === null ? null : { folder: server.folder ?? null, id: server.id },
    cluster: cluster === null ? null : { folder: cluster.folder ?? null, id: cluster.id },
    tool: filter.tool === "" ? null : filter.tool,
    outcome: filter.outcome === "" ? null : filter.outcome,
    search: search === "" ? null : search,
    olderThan,
    limit: AUDIT_PAGE + 1,
  };
}

/** One page as the core answered it: at most `AUDIT_PAGE` calls, and whether there are older
 *  ones (the core gave one more than a page). */
export type AuditPage = { readonly entries: readonly AuditEntryItem[]; readonly more: boolean };

export function pageOf(answer: readonly AuditEntryItem[]): AuditPage {
  return { entries: answer.slice(0, AUDIT_PAGE), more: answer.length > AUDIT_PAGE };
}

/** The cursor of the next page: the sequence of the last call shown, the oldest. */
export function nextCursor(shown: readonly AuditEntryItem[]): number | null {
  return shown.length === 0 ? null : (shown[shown.length - 1]?.sequence ?? null);
}

/** The rows shown once `page` is loaded after `shown`: older calls under the newer ones, each
 *  call once. */
export function withPage(shown: readonly AuditEntryItem[], page: readonly AuditEntryItem[]): AuditEntryItem[] {
  const seen = new Set(shown.map((entry) => entry.sequence));
  return [...shown, ...page.filter((entry) => !seen.has(entry.sequence))];
}

/** How many servers and cluster entries agents may do something on: a server counts when
 *  anything is turned on, on it or in its containers. */
export function openToAgents(listing: Pick<AgentServersItem, "servers" | "clusters">): {
  readonly servers: number;
  readonly clusters: number;
} {
  const any = (access: { runCommands: boolean; readFiles: boolean; writeFiles: boolean; interactiveShells: boolean }) =>
    access.runCommands || access.readFiles || access.writeFiles || access.interactiveShells;
  return {
    servers: listing.servers.filter((server) => any(server.access) || any(server.containers)).length,
    clusters: listing.clusters.filter((cluster) => any(cluster.access)).length,
  };
}

const UNITS: readonly { readonly unit: Intl.RelativeTimeFormatUnit; readonly seconds: number }[] = [
  { unit: "year", seconds: 365 * 24 * 3600 },
  { unit: "month", seconds: 30 * 24 * 3600 },
  { unit: "week", seconds: 7 * 24 * 3600 },
  { unit: "day", seconds: 24 * 3600 },
  { unit: "hour", seconds: 3600 },
  { unit: "minute", seconds: 60 },
];

/** A call's time as relative text in `language` ("5 minutes ago", "hace 5 minutos"): the
 *  largest unit it holds whole, "now" under a minute. A time ahead of `nowMs` (another
 *  machine's clock) reads as now. */
export function relativeTime(atMs: number, nowMs: number, language: string): string {
  const format = new Intl.RelativeTimeFormat(language, { numeric: "auto" });
  const ago = Math.max(0, Math.floor((nowMs - atMs) / 1000));
  for (const { unit, seconds } of UNITS) {
    if (ago >= seconds) return format.format(-Math.floor(ago / seconds), unit);
  }
  return format.format(0, "second");
}
