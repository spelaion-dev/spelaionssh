// The connection tree's logic that needs no window (src/tree.ts, SSH-35).
import assert from "node:assert/strict";
import { performance } from "node:perf_hooks";
import { test } from "node:test";
import {
  buildTree,
  folderOf,
  foldersAbove,
  moveTargets,
  parentIndex,
  parseFilter,
  serverCount,
  visibleRows,
} from "../src/tree.ts";
import { PROD_NAME, typeNameIn } from "./texts.mjs";

const server = (id, { name = id.split("/").pop(), host = "h", user = null, tags = [], description = null, env = null } = {}) => ({
  key: { folder: null, id },
  listing: { kind: "server", name, description, tags, protocol: "ssh", host, user, environment: env },
});
const prod = { kind: "type", id: "prod", name: PROD_NAME, tone: "red", guarded: true };
const english = typeNameIn("en");

const listing = {
  connections: [
    server("web-1", { host: "10.20.0.1", tags: ["web"] }),
    server("prod/eu/db-1", { name: "Database 1", host: "db1.eu", user: "deploy", tags: ["db"], env: prod }),
    server("prod/eu/web-2", { host: "10.20.0.2", tags: ["web"], env: prod, description: "Front end" }),
    server("lab/switch", { host: "10.99.0.1", env: { kind: "unknown", label: "staging" } }),
    { key: { folder: null, id: "lab/broken" }, listing: { kind: "broken", problem: "p" } },
  ],
  folders: [{ path: "prod", name: "Production servers", description: null, problem: null }],
};

test("the folders are the directories the ids name, named by their _folder.toml", () => {
  const tree = buildTree(listing, "en", english);
  assert.deepEqual(tree.root.folders.map((f) => f.name), ["lab", "Production servers"]);
  assert.deepEqual([...tree.folders.keys()].sort(), ["", "lab", "prod", "prod/eu"]);
  assert.deepEqual(tree.root.servers.map((s) => s.key.id), ["web-1"]);
  assert.equal(folderOf("prod/eu/db-1"), "prod/eu");
  assert.deepEqual(foldersAbove("prod/eu/db-1"), ["prod", "prod/eu"]);
  assert.deepEqual(moveTargets(tree), ["", "lab", "prod", "prod/eu"]);
});

test("without a filter, a folder shows its content only when open", () => {
  const tree = buildTree(listing, "en", english);
  const closed = visibleRows(tree, new Set(), []);
  assert.deepEqual(closed.map((r) => (r.kind === "folder" ? r.folder.path : r.connection.key.id)), ["lab", "prod", "web-1"]);
  const open = visibleRows(tree, new Set(["prod", "prod/eu"]), []);
  assert.deepEqual(
    open.map((r) => `${r.depth}:${r.kind === "folder" ? r.folder.path : r.connection.key.id}`),
    ["0:lab", "0:prod", "1:prod/eu", "2:prod/eu/db-1", "2:prod/eu/web-2", "0:web-1"],
  );
  assert.equal(parentIndex(open, 3), 2);
  assert.equal(parentIndex(open, 2), 1);
  assert.equal(parentIndex(open, 0), -1);
});

test("text anywhere searches names, hosts, folders, tags and descriptions", () => {
  const tree = buildTree(listing, "en", english);
  const ids = (filter) =>
    visibleRows(tree, new Set(), parseFilter(filter))
      .filter((r) => r.kind === "server")
      .map((r) => r.connection.key.id);
  assert.deepEqual(ids("web"), ["prod/eu/web-2", "web-1"]);
  assert.deepEqual(ids("DATABASE"), ["prod/eu/db-1"]);
  assert.deepEqual(ids("production"), ["prod/eu/db-1", "prod/eu/web-2"], "a folder's name");
  assert.deepEqual(ids("front"), ["prod/eu/web-2"], "a description");
  assert.deepEqual(ids("broken"), ["lab/broken"], "a file that does not load, by its id");
  assert.deepEqual(ids("nothing-like-this"), []);
});

test("`env:` finds a built-in type by its name in the interface's language (ADR-027)", () => {
  const ids = (tree, filter) =>
    visibleRows(tree, new Set(), parseFilter(filter))
      .filter((r) => r.kind === "server")
      .map((r) => r.connection.key.id);
  const spanish = buildTree(listing, "es", typeNameIn("es"));
  assert.deepEqual(ids(spanish, "env:producción"), ["prod/eu/db-1", "prod/eu/web-2"]);
  assert.deepEqual(ids(spanish, "env:prod"), ["prod/eu/db-1", "prod/eu/web-2"], "its id, in any language");
  assert.deepEqual(ids(buildTree(listing, "en", english), "env:production"), ["prod/eu/db-1", "prod/eu/web-2"]);
});

test("a term searches one field, and several terms narrow together", () => {
  const tree = buildTree(listing, "en", english);
  const ids = (filter) =>
    visibleRows(tree, new Set(), parseFilter(filter))
      .filter((r) => r.kind === "server")
      .map((r) => r.connection.key.id);
  assert.deepEqual(ids("tag:web"), ["prod/eu/web-2", "web-1"]);
  assert.deepEqual(ids("env:prod"), ["prod/eu/db-1", "prod/eu/web-2"]);
  assert.deepEqual(ids("env:staging"), ["lab/switch"]);
  assert.deepEqual(ids("user:deploy"), ["prod/eu/db-1"]);
  assert.deepEqual(ids("host:10.20."), ["prod/eu/web-2", "web-1"]);
  assert.deepEqual(ids("tag:web env:prod"), ["prod/eu/web-2"]);
  assert.deepEqual(ids("tag:"), ids(""), "an empty term is no term");
  assert.deepEqual(parseFilter("odd:x Tag:Web"), [{ field: "any", text: "odd:x" }, { field: "tag", text: "web" }]);
  const rows = visibleRows(tree, new Set(), parseFilter("db"));
  assert.deepEqual(
    rows.map((r) => (r.kind === "folder" ? `${r.folder.path}/` : r.connection.key.id)),
    ["prod/", "prod/eu/", "prod/eu/db-1"],
    "only the folders above a match, open",
  );
  assert.equal(serverCount(rows), 1);
});

test("a tree of 2,000 servers filters within one frame (PERF-7)", () => {
  const connections = [];
  for (let i = 0; i < 2000; i += 1) {
    connections.push(
      server(`team-${i % 40}/zone-${i % 7}/srv-${i}`, {
        host: `10.${i % 250}.${i % 13}.${i % 200}`,
        user: i % 3 === 0 ? "deploy" : "ana",
        tags: i % 5 === 0 ? ["web", "eu"] : ["db"],
        description: `server number ${i}`,
        env: i % 10 === 0 ? prod : null,
      }),
    );
  }
  const tree = buildTree({ connections, folders: [] }, "en", english);
  const times = [];
  for (const filter of ["srv-1", "tag:web env:prod", "number 19", "host:10.20.", "zzz", "user:deploy tag:db"]) {
    for (let run = 0; run < 5; run += 1) {
      const start = performance.now();
      visibleRows(tree, new Set(), parseFilter(filter));
      times.push(performance.now() - start);
    }
  }
  times.sort((a, b) => a - b);
  const median = times[Math.floor(times.length / 2)];
  assert.ok(median < 16, `median ${median.toFixed(2)} ms`);
  assert.equal(serverCount(visibleRows(tree, new Set(), parseFilter("tag:web env:prod"))), 200);
});
