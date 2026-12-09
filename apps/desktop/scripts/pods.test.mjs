// Kubernetes in the window, the logic that needs no window (src/pods.ts, SSH-100, SSH-101): the
// tab a pod's session becomes, a whole workload as one tab of panes, an input group's mark,
// whose kubectl reopens a pod, which pods a filter keeps, and a typed port.
import assert from "node:assert/strict";
import { test } from "node:test";
import { filesInside, hasFiles, NO_TABS, stripTabs } from "../src/connections.ts";
import { paneIds } from "../src/panes.ts";
import { performance } from "node:perf_hooks";
import { groupMark, hostOf, isLocalPodTab, LOCAL_KUBE_HOST, podFilesTab, podKey, podsFiltered, podTab, portOf, workloadKindKey, workloadOpened } from "../src/pods.ts";

const host = {
  kind: "connection",
  id: 1,
  key: { folder: null, id: "kubehost" },
  name: "Kube host",
  host: "h",
  user: "u",
  protocol: "ssh",
  guardedType: { kind: "builtIn", id: "prod" },
  environment: { name: { kind: "builtIn", id: "prod" }, tone: "red" },
  session: { kind: "open", session: 5 },
  customName: "mine",
  remoteTitle: "t",
  quick: null,
  container: null,
  pod: null,
  filesPanel: true,
};
const target = (pod) => ({ context: "test", namespace: "spelaion-panes", pod, container: null, session: "shell" });

test("a pod's session is a tab of its host's connection, named after the pod, which keeps its environment type", () => {
  const pod = target("trio-a");
  assert.deepEqual(podTab(host, pod, 9, 4), {
    ...host,
    id: 4,
    name: "trio-a",
    session: { kind: "open", session: 9 },
    customName: null,
    remoteTitle: null,
    pod,
  });
});

test("a workload opens as one tab: a pane per pod in an even grid, the first one leading with the focus", () => {
  const before = { tabs: [host], active: host.id, groups: new Map() };
  const opened = { group: 3, pods: ["trio-a", "trio-b", "trio-c"].map((name, index) => ({ target: target(name), session: 20 + index })) };
  const after = workloadOpened(before, host, opened, [10, 11, 12]);
  assert.deepEqual(
    stripTabs(after).map((tab) => tab.id),
    [1, 10],
    "the strip gets one tab more",
  );
  assert.equal(after.active, 10);
  const group = after.groups.get(10);
  assert.deepEqual(paneIds(group.layout), [10, 11, 12]);
  assert.equal(group.focused, 10);
  assert.equal(group.zoomed, false);
  const panes = after.tabs.filter((tab) => tab.id >= 10);
  assert.deepEqual(
    panes.map((tab) => [tab.name, tab.session.session, tab.pod.pod]),
    [
      ["trio-a", 20, "trio-a"],
      ["trio-b", 21, "trio-b"],
      ["trio-c", 22, "trio-c"],
    ],
  );
});

test("a workload of one pod is a plain tab, and one of none changes nothing", () => {
  const one = workloadOpened(NO_TABS, host, { group: 1, pods: [{ target: target("solo"), session: 7 }] }, [2]);
  assert.deepEqual(one.tabs.map((tab) => tab.id), [2]);
  assert.equal(one.groups.size, 0);
  assert.equal(workloadOpened(NO_TABS, host, { group: 1, pods: [] }, []), NO_TABS);
});

test("every member of a group is marked with its size and how many are not connected; others are not", () => {
  const groups = [
    { group: 1, members: [20, 21, 22], notConnected: [] },
    { group: 2, members: [30, 31], notConnected: [31] },
  ];
  for (const session of [20, 21, 22]) assert.deepEqual(groupMark(groups, session), { group: groups[0].group, size: 3, notConnected: 0 });
  assert.deepEqual(groupMark(groups, 30), { group: groups[1].group, size: 2, notConnected: 1 });
  assert.equal(groupMark(groups, 99), null);
  assert.equal(groupMark(groups, null), null);
  assert.equal(groupMark([], 20), null);
});

test("a workload's kind is a text of the interface", () => {
  assert.equal(workloadKindKey({ kind: "statefulSet" }), "pods.kind.statefulSet");
});

test("a pod's tab shows its container's files, not its host's (SSH-105)", () => {
  assert.equal(hasFiles(host), true);
  assert.equal(filesInside(host), null, "a server's tab shows its own");
  const logs = podTab(host, { ...target("trio-a"), container: "main", session: "logs" }, 9, 40);
  assert.equal(hasFiles(logs), true);
  assert.deepEqual(filesInside(logs), { kind: "pod", pod: { ...target("trio-a"), container: "main", session: "logs" } });
});

test("a pod's files are a tab of their own with no terminal, which splits into the pod's shell", () => {
  const tab = podFilesTab(host, { ...target("trio-a"), session: "logs" }, 41);
  assert.deepEqual(tab, {
    ...host,
    id: 41,
    name: "trio-a",
    session: { kind: "noTerminal" },
    customName: null,
    remoteTitle: null,
    pod: target("trio-a"),
    filesPanel: false,
  });
  assert.equal(hasFiles(tab), true);
  assert.equal(podFilesTab(host, { ...target("trio-a"), container: "sidecar" }, 42).name, "trio-a/sidecar", "a named container is in its name");
});

test("a pod of the person's own kubectl reopens with no connection; a host's, with its own", () => {
  const local = podTab(hostOf({ kind: "local" }), target("trio-a"), 9, 30);
  assert.equal(isLocalPodTab(local), true);
  assert.equal(podKey(local), null);
  assert.equal(local.guardedType, null);
  assert.equal(local.environment, null);
  assert.equal(local.name, "trio-a");
  const remote = podTab(hostOf({ kind: "host", tab: host }), target("trio-a"), 9, 31);
  assert.equal(isLocalPodTab(remote), false);
  assert.deepEqual(podKey(remote), host.key);
  // A file's id can never be the local key: the configuration's ids hold no ':'.
  assert.equal(LOCAL_KUBE_HOST.key.id.includes(":"), true);
});

const pods = (count) =>
  Array.from({ length: count }, (_, index) => ({
    name: `web-${index.toString(36).padStart(4, "0")}-${index % 7 === 0 ? "canary" : "stable"}`,
    phase: index % 13 === 0 ? "pending" : "running",
    containers: index % 5 === 0 ? ["main", "sidecar"] : ["main"],
  }));

test("a filter keeps the pods whose name, phase or containers hold every word, case aside", () => {
  const all = pods(40);
  assert.equal(podsFiltered(all, "").length, 40);
  assert.equal(podsFiltered(all, "   ").length, 40);
  assert.deepEqual(
    podsFiltered(all, "CANARY").map((pod) => pod.name),
    all.filter((pod) => pod.name.includes("canary")).map((pod) => pod.name),
  );
  assert.equal(podsFiltered(all, "pending sidecar").length, all.filter((pod) => pod.phase === "pending" && pod.containers.includes("sidecar")).length);
  assert.equal(podsFiltered(all, "nothing-like-this").length, 0);
});

test("a namespace of 2,000 pods filters well within one frame", () => {
  const all = pods(2000);
  const words = ["c", "ca", "can", "cana", "canar", "canary", "canary s", "canary sidecar", "web-00", "pending"];
  // The first filter of a listing makes its text; each keystroke after it only searches. The
  // best of a few runs leaves out a busy machine's pauses: making the text is measured on a new
  // listing each time (a listing keeps its text), and `all`'s own is made by the last run.
  let making = Infinity;
  for (let run = 0; run < 5; run++) {
    const listing = run === 4 ? all : [...all];
    const start = performance.now();
    podsFiltered(listing, "c");
    making = Math.min(making, performance.now() - start);
  }
  let slowest = 0;
  for (const filter of words) {
    let best = Infinity;
    for (let run = 0; run < 5; run++) {
      const start = performance.now();
      podsFiltered(all, filter);
      best = Math.min(best, performance.now() - start);
    }
    slowest = Math.max(slowest, best);
  }
  // One frame at 60 Hz is 16.7 ms; the list is left most of it.
  assert.ok(making < 16, `making the listing's text took ${making.toFixed(2)} ms`);
  assert.ok(slowest < 4, `the slowest filter took ${slowest.toFixed(2)} ms`);
});

test("a typed port is a whole number up to 65535; 0 only where a free one may be picked", () => {
  assert.equal(portOf("8080", 1), 8080);
  assert.equal(portOf(" 80 ", 1), 80);
  assert.equal(portOf("0", 1), null);
  assert.equal(portOf("0", 0), 0);
  assert.equal(portOf("65535", 1), 65535);
  assert.equal(portOf("65536", 1), null);
  assert.equal(portOf("80a", 1), null);
  assert.equal(portOf("-1", 0), null);
  assert.equal(portOf("", 1), null);
  assert.equal(portOf("1e3", 1), null);
});
