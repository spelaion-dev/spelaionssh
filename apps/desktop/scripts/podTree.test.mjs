// The Kubernetes tree, the logic that needs no window (src/podTree.ts, SSH-262): each level asked
// the first time it is expanded, the rows it shows and the notes in place of a level, the filter
// over them, and what a pod's or a container's menu holds.
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  contextId,
  expandable,
  namespaceId,
  newTree,
  parentRow,
  podActions,
  podId,
  rowTarget,
  runningOf,
  treeAnswered,
  treeAsked,
  treeRefreshed,
  treeRequests,
  treeRows,
  treeToggled,
  workloadOf,
} from "../src/podTree.ts";
import { stringWork } from "./stringWork.mjs";

const loaded = (items) => ({ kind: "loaded", items });
const failure = { kind: "failed", error: { kind: "failed", message: "forbidden" } };
const pod = (name, owner = null, containers = ["main"], phase = "running") => ({
  name,
  phase,
  containers,
  owner: owner === null ? null : { kind: "deployment", name: owner },
});
const trio = [pod("trio-a", "trio"), pod("trio-b", "trio"), pod("trio-c", "trio", ["main"], "pending")];
const web = [pod("web-1", "web", ["main", "sidecar"]), pod("bare")];
const workloads = [{ kind: "deployment", name: "trio", desired: 3, ready: 2, selector: { app: "trio" } }];

/** Answers every request the tree has, from `answers`, as the panel does, until it asks for
 *  nothing more; a request with no answer is left on its way. */
function answerAll(tree, answers) {
  let now = tree;
  for (let requests = treeRequests(now); requests.length > 0; requests = treeRequests(now)) {
    for (const request of requests) {
      now = treeAsked(now, request);
      const key = request.kind === "contexts" ? "contexts" : request.kind === "namespaces" ? request.context : `${request.context}/${request.namespace}`;
      const answer = answers[key];
      if (answer !== undefined) now = treeAnswered(now, request, answer, request.kind === "pods" ? workloads : []);
    }
  }
  return now;
}

const answers = {
  contexts: loaded(["admin", "malaga"]),
  admin: loaded(["default", "spelaion-panes"]),
  malaga: failure,
  "admin/spelaion-panes": loaded(trio),
  "admin/default": loaded(web),
};

const shown = (rows) => rows.map((row) => `${"  ".repeat(row.depth)}${row.kind}:${row.kind === "note" ? row.note.kind : row.kind === "pod" ? row.pod.name : row.kind === "container" ? row.container : row.kind === "namespace" ? row.namespace : row.context}`);

test("only the contexts are asked at first; a level is asked the first time it is expanded, once", () => {
  let tree = newTree(null);
  assert.deepEqual(treeRequests(tree), [{ kind: "contexts" }]);
  assert.deepEqual(shown(treeRows(tree, "")), ["note:loading"], "a loading row while the contexts are asked");
  tree = treeAsked(tree, { kind: "contexts" });
  assert.deepEqual(treeRequests(tree), [], "nothing is asked twice");
  tree = answerAll(newTree(null), answers);
  assert.deepEqual(treeRequests(tree), [], "nothing is expanded, nothing more is asked");
  assert.deepEqual(shown(treeRows(tree, "")), ["context:admin", "context:malaga"]);

  tree = treeToggled(tree, contextId("admin"));
  assert.deepEqual(treeRequests(tree), [{ kind: "namespaces", context: "admin" }]);
  tree = treeAsked(tree, treeRequests(tree)[0]);
  assert.deepEqual(shown(treeRows(tree, "")), ["context:admin", "  note:loading", "context:malaga"]);
  tree = answerAll(treeAnswered(tree, { kind: "namespaces", context: "admin" }, answers.admin, []), answers);
  tree = treeToggled(tree, namespaceId("admin", "spelaion-panes"));
  assert.deepEqual(treeRequests(tree), [{ kind: "pods", context: "admin", namespace: "spelaion-panes" }]);
  tree = answerAll(tree, answers);
  assert.deepEqual(shown(treeRows(tree, "")), [
    "context:admin",
    "  namespace:default",
    "  namespace:spelaion-panes",
    "    pod:trio-a",
    "    pod:trio-b",
    "    pod:trio-c",
    "context:malaga",
  ]);
  // Collapsed and expanded again: what was listed is kept, not asked again.
  tree = treeToggled(treeToggled(tree, contextId("admin")), contextId("admin"));
  assert.deepEqual(treeRequests(tree), []);
});

test("a namespace expanded under a collapsed context waits until the context is expanded, then is asked with it", () => {
  let tree = answerAll(newTree(null), answers);
  tree = treeToggled(tree, namespaceId("admin", "default"));
  assert.deepEqual(treeRequests(tree), []);
  tree = treeToggled(tree, contextId("admin"));
  assert.deepEqual(
    treeRequests(tree).map((request) => request.kind).sort(),
    ["namespaces", "pods"],
    "both at once",
  );
});

test("kubectl's error shows in place of the level it could not list, and an empty level says so", () => {
  let tree = answerAll(newTree(null), answers);
  tree = answerAll(treeToggled(tree, contextId("malaga")), answers);
  const rows = treeRows(tree, "");
  assert.deepEqual(shown(rows), ["context:admin", "context:malaga", "  note:failed"]);
  assert.equal(rows[2].note.error.message, "forbidden");
  const empty = answerAll(newTree(null), { contexts: loaded([]) });
  assert.deepEqual(treeRows(empty, ""), [{ kind: "note", id: "#note", depth: 0, note: { kind: "none", what: "contexts" } }]);
  const failed = answerAll(newTree(null), { contexts: failure });
  assert.equal(treeRows(failed, "")[0].note.kind, "failed");
});

test("a pod of several containers expands into them; a pod of one does not expand", () => {
  let tree = answerAll(treeToggled(newTree(null), contextId("admin")), answers);
  tree = answerAll(treeToggled(tree, namespaceId("admin", "default")), answers);
  let rows = treeRows(tree, "");
  const multi = rows.find((row) => row.kind === "pod" && row.pod.name === "web-1");
  const single = rows.find((row) => row.kind === "pod" && row.pod.name === "bare");
  assert.equal(expandable(multi), true);
  assert.equal(expandable(single), false);
  tree = treeToggled(tree, podId("admin", "default", "bare"));
  assert.equal(treeRows(tree, "").find((row) => row.kind === "pod" && row.pod.name === "bare").expanded, false, "a pod of one container never shows expanded");
  tree = treeToggled(tree, multi.id);
  rows = treeRows(tree, "");
  assert.deepEqual(shown(rows).slice(1, 6), ["  namespace:default", "    pod:web-1", "      container:main", "      container:sidecar", "    pod:bare"]);
  assert.equal(treeRequests(tree).length, 0, "a pod's containers come with it: nothing is asked");
  assert.equal(rows[parentRow(rows, 3)].id, multi.id);
  assert.equal(rows[parentRow(rows, 2)].kind, "namespace");
  assert.equal(parentRow(rows, 0), -1);
});

test("the filter keeps what matches with the rows above it; a row kept for what is under it shows expanded", () => {
  let tree = answerAll(treeToggled(newTree(null), contextId("admin")), answers);
  tree = answerAll(treeToggled(tree, namespaceId("admin", "spelaion-panes")), answers);
  tree = answerAll(treeToggled(tree, namespaceId("admin", "default")), answers);
  // Collapsed again: what is listed under it is still searched.
  tree = treeToggled(tree, namespaceId("admin", "spelaion-panes"));
  assert.deepEqual(shown(treeRows(tree, "TRIO-B")), ["context:admin", "  namespace:spelaion-panes", "    pod:trio-b"]);
  assert.equal(treeRows(tree, "trio-b")[1].expanded, true, "shown open for its match");
  // By phase, by container, by workload, every word.
  assert.deepEqual(shown(treeRows(tree, "pending")).at(-1), "    pod:trio-c");
  assert.deepEqual(shown(treeRows(tree, "sidecar")), ["context:admin", "  namespace:default", "    pod:web-1"]);
  assert.deepEqual(shown(treeRows(tree, "trio running")), ["context:admin", "  namespace:spelaion-panes", "    pod:trio-a", "    pod:trio-b"]);
  // A matching namespace keeps all of its own rows, as the person left it.
  assert.deepEqual(shown(treeRows(tree, "default")), ["context:admin", "  namespace:default", "    pod:web-1", "    pod:bare"]);
  assert.deepEqual(shown(treeRows(tree, "malaga")), ["context:malaga"]);
  assert.deepEqual(treeRows(tree, "nothing-like-this"), []);
  assert.deepEqual(treeRows(tree, "   "), treeRows(tree, ""));
});

test("a cluster entry starts open at its context and namespace, shown even where kubectl does not list them", () => {
  const tree = newTree({ context: "gone", namespace: "web" });
  assert.deepEqual(treeRequests(tree), [{ kind: "contexts" }]);
  const contexts = treeAnswered(treeAsked(tree, { kind: "contexts" }), { kind: "contexts" }, loaded(["admin"]), []);
  assert.deepEqual(treeRequests(contexts), [
    { kind: "namespaces", context: "gone" },
    { kind: "pods", context: "gone", namespace: "web" },
  ]);
  const all = answerAll(tree, { contexts: loaded(["admin"]), gone: loaded(["default"]), "gone/web": failure });
  assert.deepEqual(shown(treeRows(all, "")), ["context:gone", "  namespace:web", "    note:failed", "  namespace:default", "context:admin"]);
});

test("Ask again forgets every listing and asks again what is expanded", () => {
  let tree = answerAll(treeToggled(newTree(null), contextId("admin")), answers);
  tree = answerAll(treeToggled(tree, namespaceId("admin", "default")), answers);
  tree = treeRefreshed(tree);
  assert.deepEqual(treeRows(tree, "").map((row) => row.kind), ["note"], "asking again");
  assert.deepEqual(treeRequests(tree), [{ kind: "contexts" }]);
  tree = treeAnswered(treeAsked(tree, { kind: "contexts" }), { kind: "contexts" }, answers.contexts, []);
  assert.deepEqual(treeRequests(tree), [
    { kind: "namespaces", context: "admin" },
    { kind: "pods", context: "admin", namespace: "default" },
  ]);
});

test("a pod's menu: Shell, View logs, Forward a port… through this machine's kubectl, Files on a host's, and Open all pods of its workload", () => {
  let tree = answerAll(treeToggled(newTree(null), contextId("admin")), answers);
  tree = answerAll(treeToggled(tree, namespaceId("admin", "default")), answers);
  tree = treeToggled(tree, podId("admin", "default", "web-1"));
  const rows = treeRows(tree, "");
  const owned = rows.find((row) => row.kind === "pod" && row.pod.name === "web-1");
  const bare = rows.find((row) => row.kind === "pod" && row.pod.name === "bare");
  const container = rows.find((row) => row.kind === "container" && row.container === "sidecar");
  const local = { forward: true, files: false };
  const host = { forward: false, files: true };
  assert.deepEqual(podActions(owned, local), ["shell", "logs", "forward", "openAll"]);
  assert.deepEqual(podActions(owned, host), ["shell", "logs", "files", "openAll"]);
  assert.deepEqual(podActions(bare, local), ["shell", "logs", "forward"], "a pod of no workload has no Open all");
  assert.deepEqual(podActions(container, local), ["shell", "logs", "forward"], "a container has no Open all");
  assert.deepEqual(podActions(container, host), ["shell", "logs", "files"]);
  for (const row of rows.filter((one) => one.kind === "context" || one.kind === "namespace")) assert.deepEqual(podActions(row, local), []);
  // A pod opens in its default container, a container in itself.
  assert.deepEqual(rowTarget(owned, "shell"), { context: "admin", namespace: "default", pod: "web-1", container: null, session: "shell" });
  assert.deepEqual(rowTarget(container, "logs"), { context: "admin", namespace: "default", pod: "web-1", container: "sidecar", session: "logs" });
});

test("Open all pods of a workload finds the workload's selector and counts its running pods", () => {
  let tree = answerAll(treeToggled(newTree(null), contextId("admin")), answers);
  tree = answerAll(treeToggled(tree, namespaceId("admin", "spelaion-panes")), answers);
  const owner = { kind: "deployment", name: "trio" };
  assert.deepEqual(workloadOf(tree, "admin", "spelaion-panes", owner), workloads[0]);
  assert.equal(workloadOf(tree, "admin", "spelaion-panes", { kind: "statefulSet", name: "trio" }), null);
  assert.equal(workloadOf(tree, "admin", "spelaion-panes", null), null);
  assert.equal(workloadOf(tree, "admin", "default", owner), null, "each namespace has its own workloads, once listed");
  assert.equal(runningOf(tree, "admin", "spelaion-panes", owner), 2, "the pending pod is not opened");
  assert.equal(runningOf(tree, "admin", "elsewhere", owner), 0);
});

test("a namespace of 2,000 pods filters in work that grows with the pods, not faster", () => {
  // Counted, not timed: a runner's clock is not trustworthy (AGENTS.md), and a count is the same
  // on every machine. What it costs in milliseconds is not measured here.
  const all = Array.from({ length: 2000 }, (_, index) =>
    pod(`web-${index.toString(36).padStart(4, "0")}-${index % 7 === 0 ? "canary" : "stable"}`, "web", index % 5 === 0 ? ["main", "sidecar"] : ["main"], index % 13 === 0 ? "pending" : "running"),
  );
  // The larger tree is the same 2,000 pods twice, in a namespace of their own, so only the size
  // changes between the two, not what the filter finds.
  const bigTree = (namespaces) => {
    const big = { contexts: loaded(["admin"]), admin: loaded(namespaces) };
    let tree = treeToggled(newTree(null), contextId("admin"));
    for (const namespace of namespaces) {
      big[`admin/${namespace}`] = loaded(all.map((one) => ({ ...one })));
      tree = treeToggled(tree, namespaceId("admin", namespace));
    }
    // The rows the filter searches: the context, each namespace, each pod and each container of
    // a pod of several.
    const perNamespace = 1 + all.length + all.reduce((sum, one) => sum + (one.containers.length > 1 ? one.containers.length : 0), 0);
    return { tree: answerAll(tree, big), pods: namespaces.length * all.length, searched: 1 + namespaces.length * perNamespace };
  };
  const small = bigTree(["big-a"]);
  const large = bigTree(["big-a", "big-b"]);
  assert.equal(treeRows(small.tree, "canary").length, 2 + all.filter((one) => one.name.includes("canary")).length);
  // The first word typed lowers each pod's text, once.
  for (const one of [small, large]) treeRows(one.tree, "w");
  for (const filter of ["", "c", "ca", "can", "canary", "canary s", "canary sidecar", "web-00", "pending"]) {
    const words = filter.split(" ").filter((word) => word !== "").length;
    const [few, many] = [small, large].map((one) => {
      const work = stringWork(() => treeRows(one.tree, filter));
      assert.ok(work.includes <= words * one.searched, `"${filter}" over ${one.pods} pods searched ${work.includes} times: more than once a word for each of ${one.searched} rows`);
      assert.ok(work.toLowerCase < one.pods, `"${filter}" over ${one.pods} pods lowered ${work.toLowerCase} texts: a pod's text is lowered once, not at each keystroke`);
      return work.total;
    });
    // Twice the pods, at most twice the work (and a little): a filter that compared every pod
    // with every other would do four times as much.
    assert.ok(many <= 2.1 * few, `"${filter}": ${few} string calls over 2,000 pods, ${many} over 4,000`);
  }
});
