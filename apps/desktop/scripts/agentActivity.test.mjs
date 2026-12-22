// The MCP agents view's logic (src/agentActivity.ts, SSH-261).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  AUDIT_PAGE,
  auditFilter,
  dayText,
  durationText,
  NO_CALLS,
  NO_FILTER,
  nextCursor,
  pageOf,
  relativeTime,
  sessionsOf,
  TOOLS,
  whereOfCluster,
  whereOfServer,
  withPage,
} from "../src/agentActivity.ts";

const none = { runCommands: false, readFiles: false, writeFiles: false, interactiveShells: false, approveInApp: false };
const server = (id, folder = null, access = none, containers = none) => ({
  folder,
  id,
  access,
  containers,
  guarded: false,
  environment: null,
});
const cluster = (id, folder = null, access = none) => ({ folder, id, access, guarded: false, environment: null });
const call = (sequence) => ({
  sequence,
  atMs: 1_700_000_000_000 + sequence,
  client: "codex",
  session: "s-1",
  durationMs: 12,
  connection: { folder: null, id: "web" },
  cluster: null,
  inside: null,
  tool: "runCommand",
  request: `echo ${sequence}`,
  outcome: "done",
  message: "exit 0",
});
const listing = {
  servers: [server("web"), server("web", "/teams/ops")],
  clusters: [cluster("shop", "/teams/ops")],
};

test("with no filter, the core is asked for the latest page and one more", () => {
  assert.deepEqual(auditFilter(NO_FILTER, listing, null, null), {
    connection: null,
    cluster: null,
    tool: null,
    outcome: null,
    session: null,
    search: null,
    olderThan: null,
    callsOnly: false,
    limit: AUDIT_PAGE + 1,
  });
});

test("each filter goes to the core, the search trimmed, a team's server by its folder", () => {
  const filter = { search: "  100%_x ", tool: "readFile", outcome: "refused", where: whereOfServer(listing.servers[1]) };
  assert.deepEqual(auditFilter(filter, listing, 42, null), {
    connection: { folder: "/teams/ops", id: "web" },
    cluster: null,
    tool: "readFile",
    outcome: "refused",
    session: null,
    search: "100%_x",
    olderThan: 42,
    callsOnly: false,
    limit: AUDIT_PAGE + 1,
  });
  const personal = auditFilter({ ...NO_FILTER, where: whereOfServer(listing.servers[0]) }, listing, null, null);
  assert.deepEqual(personal.connection, { folder: null, id: "web" });
  const pods = auditFilter({ ...NO_FILTER, where: whereOfCluster(listing.clusters[0]) }, listing, null, null);
  assert.deepEqual(pods.cluster, { folder: "/teams/ops", id: "shop" });
  assert.equal(pods.connection, null);
});

test("an open session is asked for with the other filters", () => {
  const asked = auditFilter({ ...NO_FILTER, outcome: "failed" }, listing, null, "s-1");
  assert.equal(asked.session, "s-1");
  assert.equal(asked.outcome, "failed");
});

test("the sessions shown are those asked for, and one more says there are older ones", () => {
  const session = (n) => ({ session: `s-${n}`, client: "codex", startedMs: n, lastCallMs: n, calls: 1, refused: 0, failed: 0 });
  const three = [session(3), session(2), session(1)];
  assert.deepEqual(sessionsOf(three, 2), { sessions: three.slice(0, 2), more: true });
  assert.deepEqual(sessionsOf(three, 3), { sessions: three, more: false });
});

test("a call's duration reads in milliseconds, then in seconds, in the interface's language", () => {
  // The spaces between a number and its unit are not the same in every version of the tables.
  const read = (ms, language) => durationText(ms, language).replace(/\s/g, " ");
  assert.equal(read(0, "en"), "0 ms");
  assert.equal(read(999, "en"), "999 ms");
  assert.equal(read(1234, "en"), "1.2 sec");
  assert.equal(read(1234, "es"), "1,2 s");
  assert.equal(read(95_000, "es"), "95 s");
});

test("the days of a clearing read in the interface's language, and its record can be filtered for", () => {
  const noon = new Date(2026, 9, 3, 12).getTime();
  assert.equal(dayText(noon, "en"), "October 3, 2026");
  assert.equal(dayText(noon, "es"), "3 de octubre de 2026");
  assert.ok(TOOLS.includes("clearAudit"));
});

test("a search of spaces is no search, and a server no longer listed filters by nothing", () => {
  assert.equal(auditFilter({ ...NO_FILTER, search: "   " }, listing, null, null).search, null);
  const gone = auditFilter({ ...NO_FILTER, where: "server:gone" }, listing, null, null);
  assert.equal(gone.connection, null);
  assert.equal(gone.cluster, null);
});

test("a page shows at most 200 calls and knows whether there are older ones", () => {
  const full = Array.from({ length: AUDIT_PAGE + 1 }, (_, n) => call(1000 - n));
  const page = pageOf({ entries: full, total: 1000 });
  assert.equal(page.total, 1000);
  assert.equal(page.entries.length, AUDIT_PAGE);
  assert.equal(page.more, true);
  assert.equal(page.entries[AUDIT_PAGE - 1].sequence, 1000 - AUDIT_PAGE + 1);
  const last = pageOf({ entries: full.slice(0, AUDIT_PAGE), total: AUDIT_PAGE });
  assert.equal(last.entries.length, AUDIT_PAGE);
  assert.equal(last.more, false);
  assert.deepEqual(pageOf({ entries: [], total: 0 }), NO_CALLS);
});

test("Load more asks for what is older than the last call shown, and adds each call once", () => {
  assert.equal(nextCursor([]), null);
  const first = [call(450), call(449), call(448)];
  assert.equal(nextCursor(first), 448);
  // A call shown already (the same sequence) is not shown twice.
  const shown = withPage(first, [call(448), call(447), call(446)]);
  assert.deepEqual(
    shown.map((entry) => entry.sequence),
    [450, 449, 448, 447, 446],
  );
  assert.equal(nextCursor(shown), 446);
});

test("a call's time reads relative, in the interface's language", () => {
  const now = Date.UTC(2026, 11, 10, 12, 0, 0);
  assert.equal(relativeTime(now - 10_000, now, "en"), "now");
  assert.equal(relativeTime(now + 60_000, now, "en"), "now");
  assert.equal(relativeTime(now - 5 * 60_000, now, "en"), "5 minutes ago");
  assert.equal(relativeTime(now - 3 * 3600_000, now, "en"), "3 hours ago");
  assert.equal(relativeTime(now - 26 * 3600_000, now, "en"), "yesterday");
  assert.equal(relativeTime(now - 9 * 24 * 3600_000, now, "en"), "last week");
  assert.equal(relativeTime(now - 5 * 60_000, now, "es"), "hace 5 minutos");
});
