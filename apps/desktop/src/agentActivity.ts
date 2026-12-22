// The MCP agents page's Activity logic (SSH-261, MCP-5): which page of the audit to ask the core
// for, how a page joins the rows already shown, and how a call's time and duration read. The audit itself is
// read, filtered and searched by the core (`agent_audit`): this only says what to ask and shows
// what comes back.
import type {
  AgentClusterItem,
  AgentServerItem,
  AgentServersItem,
  AuditEntryItem,
  AuditFilterItem_Deserialize,
  AuditOutcomeItem,
  AuditPageItem_Serialize,
  AuditSessionItem,
  AuditToolItem,
} from "./bindings";
import { serverKey } from "./agents.ts";

/** How many calls or sessions a page shows: the first one, and each "Load more". */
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
  "unknownTool",
  "clearAudit",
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
 *  more; of one `session` of the MCP server when it is open. A server or cluster no longer listed filters by nothing; a search of spaces only is
 *  no search. */
export function auditFilter(
  filter: ActivityFilter,
  listing: Pick<AgentServersItem, "servers" | "clusters">,
  olderThan: number | null,
  session: string | null,
): AuditFilterItem_Deserialize {
  const server = listing.servers.find((each) => whereOfServer(each) === filter.where) ?? null;
  const cluster = listing.clusters.find((each) => whereOfCluster(each) === filter.where) ?? null;
  const search = filter.search.trim();
  return {
    connection: server === null ? null : { folder: server.folder ?? null, id: server.id },
    cluster: cluster === null ? null : { folder: cluster.folder ?? null, id: cluster.id },
    tool: filter.tool === "" ? null : filter.tool,
    outcome: filter.outcome === "" ? null : filter.outcome,
    session,
    search: search === "" ? null : search,
    olderThan,
    callsOnly: false,
    limit: AUDIT_PAGE + 1,
  };
}

/** One page as the core answered it: at most `AUDIT_PAGE` calls, whether there are older ones
 *  (the core gave one more than a page), and how many the filters keep in all. */
export type AuditPage = { readonly entries: readonly AuditEntryItem[]; readonly more: boolean; readonly total: number };

export const NO_CALLS: AuditPage = { entries: [], more: false, total: 0 };

export function pageOf(answer: AuditPageItem_Serialize): AuditPage {
  return { entries: answer.entries.slice(0, AUDIT_PAGE), more: answer.entries.length > AUDIT_PAGE, total: answer.total };
}

/** The sessions shown of those asked for (`shown` and one more), and whether there are older
 *  ones. */
export type SessionPage = { readonly sessions: readonly AuditSessionItem[]; readonly more: boolean };

export function sessionsOf(answer: readonly AuditSessionItem[], shown: number): SessionPage {
  return { sessions: answer.slice(0, shown), more: answer.length > shown };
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

/** The day of the oldest or the newest call of a clearing (ADR-038), in `language`: "October 3,
 *  2026", "3 de octubre de 2026". */
export function dayText(atMs: number, language: string): string {
  return new Intl.DateTimeFormat(language, { dateStyle: "long" }).format(new Date(atMs));
}

/** How long a call took, in `language`: "80 ms", then seconds with one decimal at most ("1.2
 *  sec", "1,2 s"). */
export function durationText(ms: number, language: string): string {
  const [value, unit] = ms < 1000 ? [ms, "millisecond"] : [ms / 1000, "second"];
  return new Intl.NumberFormat(language, { style: "unit", unit, unitDisplay: "short", maximumFractionDigits: 1 }).format(value);
}
