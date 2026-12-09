// A host's Kubernetes in the window (SSH-100, CONT-8), the logic that needs no window: the tab
// a pod's session becomes, a whole workload opened as one tab of panes, and what marks a pane
// whose session is in an input group (ADR-009). The core lists the pods, checks every name and
// holds the groups.
import type { InputGroupItem, OpenedWorkloadItem_Serialize, PodTargetItem_Serialize, WorkloadItem } from "./bindings";
import { addedTab, type Tab, type Tabs } from "./connections.ts";
import { tiled } from "./panes.ts";

/** A pod a session was opened in: kept with its tab, so a split or a duplicate opens the same
 *  pod again, through its tab's host. */
export type PodTab = PodTargetItem_Serialize;

/** The tab a pod's session becomes, as tab `id`: its host's connection (and so its environment
 *  type, which still asks before a paste), named after the pod. */
export function podTab(host: Tab, pod: PodTab, session: number, id: number): Tab {
  return {
    ...host,
    id,
    name: pod.pod,
    session: { kind: "open", session },
    customName: null,
    remoteTitle: null,
    quick: null,
    container: null,
    pod,
  };
}

/** The tab of a pod's files alone (SSH-105), as tab `id`: no terminal, its explorer opening the
 *  files of the pod's container through its host's `kubectl`. A split of it opens that
 *  container's shell. */
export function podFilesTab(host: Tab, pod: PodTab, id: number): Tab {
  return {
    ...host,
    id,
    name: pod.container === null ? pod.pod : `${pod.pod}/${pod.container}`,
    session: { kind: "noTerminal" },
    customName: null,
    remoteTitle: null,
    quick: null,
    container: null,
    pod: { ...pod, session: "shell" },
    filesPanel: false,
  };
}

/** A workload opened at once (SSH-100): one tab whose panes are its pods, in an even grid, the
 *  first pane the tab's leader with the focus. `ids` gives each pane its tab id, in order. */
export function workloadOpened(tabs: Tabs, host: Tab, opened: OpenedWorkloadItem_Serialize, ids: readonly number[]): Tabs {
  const panes = opened.pods.map((pod, index) => podTab(host, pod.target, pod.session, ids[index] ?? -1));
  const [leader, ...rest] = panes;
  if (!leader) return tabs;
  const added = addedTab(tabs, leader);
  if (rest.length === 0) return added;
  const groups = new Map(added.groups).set(leader.id, { layout: tiled(panes.map((pane) => pane.id)), focused: leader.id, zoomed: false });
  return { ...added, tabs: [...added.tabs, ...rest], groups };
}

/** What a member of an input group shows (ADR-009): which group, how many sessions it has and
 *  how many of them are not connected now; `null` for a session in no group. */
export function groupMark(
  groups: readonly InputGroupItem[],
  session: number | null,
): { readonly group: number; readonly size: number; readonly notConnected: number } | null {
  if (session === null) return null;
  const group = groups.find((candidate) => candidate.members.includes(session));
  return group ? { group: group.group, size: group.members.length, notConnected: group.notConnected.length } : null;
}

/** A workload's kind as a key of the interface's texts. */
export function workloadKindKey(workload: WorkloadItem): string {
  return `pods.kind.${workload.kind}`;
}
