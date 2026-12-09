// Kubernetes in the window (SSH-100, SSH-101, CONT-7, CONT-8), the logic that needs no window:
// whose kubectl a browser uses, the tab a pod's session becomes, a whole workload opened as one
// tab of panes, which pods a filter keeps, and what marks a pane whose session is in an input
// group (ADR-009). The core lists the pods, checks every name and holds the groups.
import type {
  ConnectionKeyItem_Serialize,
  InputGroupItem,
  OpenedClusterItem_Serialize,
  OpenedWorkloadItem_Serialize, PodItem, PodTargetItem_Serialize, WorkloadItem } from "./bindings";
import { addedTab, type ConnectionKey, type Tab, type Tabs } from "./connections.ts";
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

/** Whose `kubectl` a browser uses: a host's, beside its tab's session; the person's own (the
 *  settings'), in the side panel; or a cluster entry's (SSH-199), in the side panel, starting at
 *  its context, namespace and pods, through the tab its pods open from (`clusterHost`). */
export type PodsOf =
  | { readonly kind: "host"; readonly tab: Tab }
  | { readonly kind: "local" }
  | { readonly kind: "cluster"; readonly tab: Tab; readonly opened: OpenedClusterItem_Serialize };

/** The key of a tab of a pod opened through the person's own `kubectl`: no connection is behind
 *  it, and the configuration's ids can never hold a `:`, so it never names a file. */
export const THIS_MACHINE_KUBE: ConnectionKey = { folder: null, id: "local:kubernetes" };

/** Whether `tab` is a pod's session through the person's own `kubectl`. */
export function isLocalPodTab(tab: Pick<Tab, "key">): boolean {
  return tab.key.folder === null && tab.key.id === THIS_MACHINE_KUBE.id;
}

/** The connection whose `kubectl` reopens `tab`'s pod: its host's, or `null` for the person's. */
export function podKey(tab: Tab): ConnectionKeyItem_Serialize | null {
  return isLocalPodTab(tab) ? null : tab.key;
}

/** The tab a pod's session through the person's own `kubectl` is made from: no connection, no
 *  environment type. */
export const LOCAL_KUBE_HOST: Tab = {
  kind: "connection",
  id: 0,
  key: THIS_MACHINE_KUBE,
  name: "",
  host: "",
  protocol: "local",
  user: null,
  guardedType: null,
  environment: null,
  session: { kind: "opening" },
  customName: null,
  remoteTitle: null,
  quick: null,
  container: null,
  pod: null,
  filesPanel: false,
};

/** The tab `of`'s pods open from: its host's tab, or `LOCAL_KUBE_HOST`. */
export function hostOf(of: PodsOf): Tab {
  switch (of.kind) {
    case "host":
    case "cluster":
      return of.tab;
    case "local":
      return LOCAL_KUBE_HOST;
    default: {
      const unknown: never = of;
      return unknown;
    }
  }
}

/** Each listing's pods as the text a filter searches, lowered once per listing. */
const searchable = new WeakMap<readonly PodItem[], readonly string[]>();

/** The pods whose name, phase or containers hold every word of `filter` (case aside). The text
 *  searched is made once per listing, so a namespace of thousands filters within a frame. */
export function podsFiltered(pods: readonly PodItem[], filter: string): PodItem[] {
  const words = filter.toLowerCase().split(/\s+/).filter((word) => word !== "");
  if (words.length === 0) return [...pods];
  let texts = searchable.get(pods);
  if (!texts) {
    texts = pods.map((pod) => `${pod.name} ${pod.phase} ${pod.containers.join(" ")}`.toLowerCase());
    searchable.set(pods, texts);
  }
  const found = texts;
  return pods.filter((_, index) => words.every((word) => (found[index] ?? "").includes(word)));
}

/** A port typed in the forward's form: a whole number from `min` to 65535, else `null`. */
export function portOf(text: string, min: 0 | 1): number | null {
  if (!/^\d{1,5}$/.test(text.trim())) return null;
  const port = Number(text.trim());
  return port >= min && port <= 65535 ? port : null;
}
