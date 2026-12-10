// Cluster entries in the window (SSH-199): what needs no window. The labels the editor reads and
// writes as text, the tab a cluster's pods open from, and the pod the Kubernetes tree selects
// first.
import type { ClusterPodsItem, OpenedClusterItem_Serialize, PodItem_Serialize, WorkloadItem, WorkloadKindItem } from "./bindings";
import type { Connection } from "./connections.ts";
import { displayName } from "./connections.ts";
import type { Tab } from "./connections.ts";
import { LOCAL_KUBE_HOST } from "./pods.ts";

/** Labels as the editor shows them: `key=value`, comma-separated, sorted by key. */
export function labelsText(labels: Partial<Record<string, string>>): string {
  return Object.entries(labels)
    .flatMap(([key, value]) => (value === undefined ? [] : [`${key}=${value}`]))
    .sort()
    .join(", ");
}

/** The labels a text says: `key=value` separated by commas or lines, blanks aside. `null` when
 *  a part is not one key and one value, or the text says none. The names themselves are checked
 *  by the configuration, as a file's are. */
export function parseLabels(text: string): Record<string, string> | null {
  const labels: Record<string, string> = {};
  const parts = text
    .split(/[,\n]/)
    .map((part) => part.trim())
    .filter((part) => part !== "");
  for (const part of parts) {
    const equals = part.indexOf("=");
    if (equals < 0 || part.indexOf("=", equals + 1) >= 0) return null;
    const key = part.slice(0, equals).trim();
    const value = part.slice(equals + 1).trim();
    if (key === "" || value === "") return null;
    labels[key] = value;
  }
  return parts.length === 0 ? null : labels;
}

/** The tab a cluster entry's pods open from: its server's, when it names one (the pods open
 *  through that server's `kubectl`), else the person's own `kubectl`'s. Either way its
 *  environment type, when guarded, asks before a whole workload opens (ADR-009). */
export function clusterHost(opened: OpenedClusterItem_Serialize, connections: readonly Connection[]): Tab {
  if (opened.server === null) return { ...LOCAL_KUBE_HOST, name: opened.name, guardedType: opened.guardedType };
  const server = opened.server;
  const connection = connections.find((candidate) => candidate.key.id === server.id && (candidate.key.folder ?? null) === (server.folder ?? null));
  return {
    ...LOCAL_KUBE_HOST,
    key: server,
    name: connection ? displayName(connection) : server.id,
    protocol: "ssh",
    guardedType: opened.guardedType,
  };
}

/** The pod the Kubernetes tree selects first in a cluster entry's namespace (SSH-199, SSH-262):
 *  the first of its workload's, or of the workload whose selector is the entry's own; else the
 *  namespace's first. */
export function startPod(pods: readonly PodItem_Serialize[], workloads: readonly WorkloadItem[], entry: ClusterPodsItem): PodItem_Serialize | undefined {
  const owned = (kind: WorkloadKindItem, name: string) => pods.find((pod) => pod.owner?.kind === kind && pod.owner.name === name);
  const found = (() => {
    switch (entry.kind) {
      case "all":
        return undefined;
      case "workload":
        return owned(entry.workloadKind, entry.name);
      case "selector": {
        const workload = workloads.find((candidate) => labelsText(candidate.selector) === labelsText(entry.labels));
        return workload ? owned(workload.kind, workload.name) : undefined;
      }
      default: {
        const unknown: never = entry;
        return unknown;
      }
    }
  })();
  return found ?? pods[0];
}
