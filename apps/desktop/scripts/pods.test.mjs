// A host's Kubernetes in the window, the logic that needs no window (src/pods.ts, SSH-100): the
// tab a pod's session becomes, a whole workload as one tab of panes, and an input group's mark.
import assert from "node:assert/strict";
import { test } from "node:test";
import { filesInside, hasFiles, NO_TABS, stripTabs } from "../src/connections.ts";
import { paneIds } from "../src/panes.ts";
import { groupMark, podFilesTab, podTab, workloadKindKey, workloadOpened } from "../src/pods.ts";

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
