// Cluster entries in the window, the logic that needs no window (src/clusters.ts and the tree's
// cluster rows, SSH-199): the labels the editor reads and writes, the tab a cluster's pods open
// from, the workload the browser starts at, and where the entries show in the tree.
import assert from "node:assert/strict";
import { test } from "node:test";
import { clusterHost, labelsText, parseLabels, startPod } from "../src/clusters.ts";
import { isLocalPodTab, podKey } from "../src/pods.ts";
import { buildTree, folderKey, isSelected, parentIndex, parseFilter, selectionOf, visibleRows } from "../src/tree.ts";

const TEAM = "C:/teams/infra";
const prod = { name: { kind: "builtIn", id: "prod" }, tone: "red", guarded: true };

const cluster = (id, folder, { name = id, namespace = "web", state = { kind: "ready" }, environment = null } = {}) => ({
  key: { folder, id },
  listing: { kind: "cluster", name, description: null, namespace, environment, state },
});

const listing = {
  connections: [
    { key: { folder: null, id: "web-1" }, listing: { kind: "server", name: "web-1", description: null, tags: [], protocol: "ssh", host: "h", user: null, environment: null } },
    { key: { folder: TEAM, id: "bastion" }, listing: { kind: "server", name: "bastion", description: null, tags: [], protocol: "ssh", host: "b", user: null, environment: null } },
  ],
  folders: [],
  teams: [{ root: TEAM, name: "infra", trust: { kind: "trusted", changes: 0 }, readOnly: false }],
  teamsProblem: null,
  clusters: [
    cluster("staging", null, { name: "Staging", namespace: "shop" }),
    cluster("panes", TEAM, { name: "Panes", namespace: "spelaion-panes", state: { kind: "toReview" } }),
    cluster("apps", TEAM, { name: "Apps", namespace: "apps" }),
  ],
};

test("labels are written key=value, sorted, and read back from commas or lines", () => {
  assert.equal(labelsText({ tier: "front", app: "web" }), "app=web, tier=front");
  assert.deepEqual(parseLabels("app=web, tier = front\nzone=a"), { app: "web", tier: "front", zone: "a" });
  assert.deepEqual(parseLabels(labelsText({ app: "web" })), { app: "web" });
});

test("a part that is not one key and one value, or no label at all, is refused", () => {
  for (const text of ["", " , ", "app", "app=", "=web", "app=web=x", "app=web, tier"]) assert.equal(parseLabels(text), null, text);
});

test("the tree selects the first pod of the entry's workload, or of the one with its selector, else the namespace's first", () => {
  const workloads = [
    { kind: "deployment", name: "api", desired: 1, ready: 1, selector: { app: "api" } },
    { kind: "statefulSet", name: "db", desired: 1, ready: 1, selector: { app: "db", tier: "data" } },
    { kind: "deployment", name: "db", desired: 1, ready: 1, selector: { app: "db2" } },
  ];
  const pod = (name, kind, owner) => ({ name, phase: "running", containers: ["main"], owner: kind === null ? null : { kind, name: owner } });
  const pods = [pod("api-1", "deployment", "api"), pod("bare", null, null), pod("db-0", "statefulSet", "db"), pod("db-x1", "deployment", "db")];
  const named = (entry) => startPod(pods, workloads, entry)?.name;
  assert.equal(named({ kind: "all" }), "api-1");
  assert.equal(named({ kind: "workload", workloadKind: "deployment", name: "db" }), "db-x1");
  assert.equal(named({ kind: "workload", workloadKind: "statefulSet", name: "db" }), "db-0");
  assert.equal(named({ kind: "selector", labels: { tier: "data", app: "db" } }), "db-0");
  assert.equal(named({ kind: "workload", workloadKind: "job", name: "gone" }), "api-1");
  assert.equal(named({ kind: "selector", labels: { app: "none" } }), "api-1");
  assert.equal(startPod([], workloads, { kind: "workload", workloadKind: "job", name: "gone" }), undefined);
});

test("an entry without a server opens through the person's kubectl; with one, through that server's", () => {
  const opened = { key: { folder: TEAM, id: "panes" }, name: "Panes", context: "admin", namespace: "web", pods: { kind: "all" }, server: null, guardedType: null };
  const own = clusterHost(opened, []);
  assert.ok(isLocalPodTab(own));
  assert.equal(podKey(own), null);
  assert.equal(own.name, "Panes");
  const bastion = { key: { folder: TEAM, id: "bastion" }, listing: listing.connections[1].listing };
  const through = clusterHost({ ...opened, server: { folder: TEAM, id: "bastion" }, guardedType: prod.name }, [bastion]);
  assert.deepEqual(podKey(through), { folder: TEAM, id: "bastion" });
  assert.equal(through.name, "bastion");
  assert.deepEqual(through.guardedType, prod.name);
  // A server of the same id in another layer is not it.
  const other = clusterHost({ ...opened, server: { folder: TEAM, id: "web-1" } }, [{ key: { folder: null, id: "web-1" }, listing: listing.connections[0].listing }]);
  assert.equal(other.name, "web-1");
  assert.deepEqual(podKey(other), { folder: TEAM, id: "web-1" });
});

test("each layer's entries follow its servers, sorted by name, a team's inside its group", () => {
  const tree = buildTree(listing, "en");
  const label = (row) => `${row.depth}:${row.kind}:${row.kind === "cluster" ? row.cluster.key.id : row.kind === "server" ? row.connection.key.id : row.kind === "team" ? row.team.item.name : row.folder.path}`;
  assert.deepEqual(visibleRows(tree, new Set(), []).map(label), ["0:server:web-1", "0:cluster:staging", "0:team:infra"]);
  const open = visibleRows(tree, new Set([folderKey(TEAM, "")]), []);
  assert.deepEqual(open.map(label), ["0:server:web-1", "0:cluster:staging", "0:team:infra", "1:server:bastion", "1:cluster:apps", "1:cluster:panes"]);
  // A team's entry goes back to its group; the selection tells one layer's entry from another's.
  assert.equal(parentIndex(open, 5), 2);
  const panes = open[5];
  assert.deepEqual(selectionOf(panes), { kind: "cluster", key: { folder: TEAM, id: "panes" } });
  assert.ok(isSelected(panes, { kind: "cluster", key: { folder: TEAM, id: "panes" } }));
  assert.ok(!isSelected(panes, { kind: "cluster", key: { folder: null, id: "panes" } }));
});

test("the filter finds an entry by its name or namespace, and keeps its team's group", () => {
  const tree = buildTree(listing, "en");
  const shown = (text) => visibleRows(tree, new Set(), parseFilter(text)).map((row) => (row.kind === "cluster" ? row.cluster.key.id : row.kind));
  assert.deepEqual(shown("spelaion-panes"), ["team", "panes"]);
  assert.deepEqual(shown("staging"), ["staging"]);
  assert.deepEqual(shown("name:apps"), ["team", "apps"]);
  assert.deepEqual(shown("host:h"), ["server"]);
});
