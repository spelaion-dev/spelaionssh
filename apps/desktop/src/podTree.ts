// The Kubernetes tree (SSH-262, CONT-7, CONT-8, CONT-9), the logic that needs no window:
// contexts (clusters), their namespaces, a namespace's pods and a pod's containers, each level
// asked of `kubectl` the first time it is expanded; the rows the tree shows, which the filter
// narrows; and what a pod's or a container's menu holds. The core lists, checks every name and
// builds every command (ADR-015): nothing here filters what `kubectl` is asked.
import type { CommandError, ContainerSessionItem, PodItem_Serialize, PodOwnerItem, WorkloadItem } from "./bindings";
import type { PodTab } from "./pods.ts";

/** One level's listing, as `kubectl` answered. */
export type Listing<T> =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly items: readonly T[] }
  | { readonly kind: "failed"; readonly error: CommandError };

/** What the tree knows: each listing asked so far (by context, by namespace), what is expanded,
 *  and a cluster entry's context and namespace (SSH-199), shown even where the kubeconfig does
 *  not list them, so that `kubectl` says why rather than another cluster being shown. */
export type PodTree = {
  /** `null`: not asked yet. */
  readonly contexts: Listing<string> | null;
  readonly namespaces: ReadonlyMap<string, Listing<string>>;
  readonly pods: ReadonlyMap<string, Listing<PodItem_Serialize>>;
  /** A namespace's workloads, asked with its pods: "Open all pods of" needs their selectors. */
  readonly workloads: ReadonlyMap<string, readonly WorkloadItem[]>;
  readonly expanded: ReadonlySet<string>;
  readonly start: { readonly context: string; readonly namespace: string } | null;
};

/** A listing to ask `kubectl` for. */
export type TreeRequest =
  | { readonly kind: "contexts" }
  | { readonly kind: "namespaces"; readonly context: string }
  | { readonly kind: "pods"; readonly context: string; readonly namespace: string };

export function contextId(context: string): string {
  return JSON.stringify([context]);
}
export function namespaceId(context: string, namespace: string): string {
  return JSON.stringify([context, namespace]);
}
export function podId(context: string, namespace: string, pod: string): string {
  return JSON.stringify([context, namespace, pod]);
}

/** A tree with nothing asked: a cluster entry's starts open at its context and namespace. */
export function newTree(start: { readonly context: string; readonly namespace: string } | null): PodTree {
  return {
    contexts: null,
    namespaces: new Map(),
    pods: new Map(),
    workloads: new Map(),
    expanded: new Set(start === null ? [] : [contextId(start.context), namespaceId(start.context, start.namespace)]),
    start,
  };
}

/** The ids of a row's place: `[context]`, `[context, namespace]` or `[context, namespace, pod]`. */
function partsOf(id: string): readonly string[] {
  try {
    const parts: unknown = JSON.parse(id);
    return Array.isArray(parts) && parts.every((part) => typeof part === "string") ? parts : [];
  } catch {
    return [];
  }
}

/** What has to be asked now: the contexts at first, then the namespaces of each expanded context
 *  and the pods of each expanded namespace under an expanded context, that have no listing yet. */
export function treeRequests(tree: PodTree): TreeRequest[] {
  if (tree.contexts === null) return [{ kind: "contexts" }];
  const requests: TreeRequest[] = [];
  for (const id of tree.expanded) {
    const parts = partsOf(id);
    const [context, namespace] = parts;
    if (parts.length === 1 && context !== undefined && !tree.namespaces.has(context)) {
      requests.push({ kind: "namespaces", context });
    } else if (
      parts.length === 2 &&
      context !== undefined &&
      namespace !== undefined &&
      tree.expanded.has(contextId(context)) &&
      !tree.pods.has(id)
    ) {
      requests.push({ kind: "pods", context, namespace });
    }
  }
  return requests;
}

/** The tree with `request` on its way. */
export function treeAsked(tree: PodTree, request: TreeRequest): PodTree {
  return treeAnswered(tree, request, { kind: "loading" }, []);
}

/** The tree with `kubectl`'s answer to `request`; a namespace's workloads come with its pods. */
export function treeAnswered(
  tree: PodTree,
  request: TreeRequest,
  listing: Listing<string> | Listing<PodItem_Serialize>,
  workloads: readonly WorkloadItem[],
): PodTree {
  switch (request.kind) {
    case "contexts":
      return { ...tree, contexts: listing as Listing<string> };
    case "namespaces":
      return { ...tree, namespaces: new Map(tree.namespaces).set(request.context, listing as Listing<string>) };
    case "pods": {
      const id = namespaceId(request.context, request.namespace);
      return {
        ...tree,
        pods: new Map(tree.pods).set(id, listing as Listing<PodItem_Serialize>),
        workloads: new Map(tree.workloads).set(id, workloads),
      };
    }
    default: {
      const unknown: never = request;
      return unknown;
    }
  }
}

/** The tree with the row `id` expanded (`open`), collapsed, or the other way round. */
export function treeToggled(tree: PodTree, id: string, open?: boolean): PodTree {
  const now = tree.expanded.has(id);
  const next = open ?? !now;
  if (next === now) return tree;
  const expanded = new Set(tree.expanded);
  if (next) expanded.add(id);
  else expanded.delete(id);
  return { ...tree, expanded };
}

/** "Ask again": every listing forgotten, what is expanded kept, so it is all asked again. */
export function treeRefreshed(tree: PodTree): PodTree {
  return { ...tree, contexts: null, namespaces: new Map(), pods: new Map(), workloads: new Map() };
}

/** A line in place of a level's rows: asking, `kubectl`'s error, or an empty level. */
export type TreeNote =
  | { readonly kind: "loading"; readonly what: "contexts" | "namespaces" | "pods" }
  | { readonly kind: "failed"; readonly error: CommandError }
  | { readonly kind: "none"; readonly what: "contexts" | "namespaces" | "pods" };

export type TreeRow =
  | { readonly kind: "context"; readonly id: string; readonly depth: 0; readonly context: string; readonly expanded: boolean }
  | {
      readonly kind: "namespace";
      readonly id: string;
      readonly depth: 1;
      readonly context: string;
      readonly namespace: string;
      readonly expanded: boolean;
    }
  | {
      readonly kind: "pod";
      readonly id: string;
      readonly depth: 2;
      readonly context: string;
      readonly namespace: string;
      readonly pod: PodItem_Serialize;
      /** Only a pod of more than one container expands, into its containers. */
      readonly expandable: boolean;
      readonly expanded: boolean;
    }
  | {
      readonly kind: "container";
      readonly id: string;
      readonly depth: 3;
      readonly context: string;
      readonly namespace: string;
      readonly pod: PodItem_Serialize;
      readonly container: string;
    }
  | { readonly kind: "note"; readonly id: string; readonly depth: number; readonly note: TreeNote };

/** Rows built under one node, and whether any of them (a note aside) matches the filter. */
type Built = { readonly rows: readonly TreeRow[]; readonly matched: boolean };

const NOTHING: Built = { rows: [], matched: false };

/** Each pod as the text the filter searches, lowered once: its name, its phase, its containers
 *  and its workload. So a namespace of thousands filters within a frame. */
const podTexts = new WeakMap<PodItem_Serialize, string>();

function podText(pod: PodItem_Serialize): string {
  let text = podTexts.get(pod);
  if (text === undefined) {
    text = `${pod.name} ${pod.phase} ${pod.containers.join(" ")} ${pod.owner === null ? "" : pod.owner.name}`.toLowerCase();
    podTexts.set(pod, text);
  }
  return text;
}

/** The rows the tree shows: each expanded level's rows under it, a note where a level is being
 *  asked, failed or is empty. The filter keeps the rows whose text, with the text of the rows
 *  above them, holds every one of its words (case aside), and the rows above a kept one; a row
 *  kept only for what is under it shows expanded. */
export function treeRows(tree: PodTree, filter: string): TreeRow[] {
  const words = filter.toLowerCase().split(/\s+/).filter((word) => word !== "");
  const filtering = words.length > 0;
  /** `lower`: the row's text and its parents', lowered. */
  const matches = (lower: string) => words.every((word) => lower.includes(word));
  const note = (id: string, depth: number, value: TreeNote): Built => ({ rows: [{ kind: "note", id: `${id}#note`, depth, note: value }], matched: false });
  /** A node's rows: itself, then its children when it shows expanded. */
  const node = (row: (expanded: boolean) => TreeRow, lower: string, open: boolean, children: () => Built): Built => {
    const own = filtering && matches(lower);
    if (!filtering) return { rows: [row(open), ...(open ? children().rows : [])], matched: true };
    const kids = children();
    if (!own && !kids.matched) return NOTHING;
    const expanded = own ? open : true;
    return { rows: [row(expanded), ...(expanded ? kids.rows : [])], matched: true };
  };
  /** A listing's rows: a note while it is asked, failed or empty; else each item's node. */
  const listed = <T>(
    listing: Listing<T> | null | undefined,
    id: string,
    depth: number,
    what: "contexts" | "namespaces" | "pods",
    extra: T | null,
    item: (value: T) => Built,
  ): Built => {
    if (listing === undefined) return NOTHING;
    if (listing === null || listing.kind === "loading") return note(id, depth, { kind: "loading", what });
    if (listing.kind === "failed") return note(id, depth, { kind: "failed", error: listing.error });
    const items = extra !== null && !listing.items.includes(extra) ? [extra, ...listing.items] : listing.items;
    if (items.length === 0) return note(id, depth, { kind: "none", what });
    const built = items.map(item);
    return { rows: built.flatMap((one) => one.rows), matched: built.some((one) => one.matched) };
  };
  const start = tree.start;
  return [
    ...listed(tree.contexts, "", 0, "contexts", start?.context ?? null, (context) => {
      const cid = contextId(context);
      return node(
        (expanded) => ({ kind: "context", id: cid, depth: 0, context, expanded }),
        context.toLowerCase(),
        tree.expanded.has(cid),
        () =>
          listed(tree.namespaces.get(context), cid, 1, "namespaces", start?.context === context ? start.namespace : null, (namespace) => {
            const nid = namespaceId(context, namespace);
            const place = `${context} ${namespace}`.toLowerCase();
            return node(
              (expanded) => ({ kind: "namespace", id: nid, depth: 1, context, namespace, expanded }),
              place,
              tree.expanded.has(nid),
              () =>
                listed(tree.pods.get(nid), nid, 2, "pods", null, (pod) => {
                  const pid = podId(context, namespace, pod.name);
                  const text = filtering ? `${place} ${podText(pod)}` : "";
                  const expandable = pod.containers.length > 1;
                  return node(
                    (expanded) => ({ kind: "pod", id: pid, depth: 2, context, namespace, pod, expandable, expanded: expandable && expanded }),
                    text,
                    expandable && tree.expanded.has(pid),
                    () => {
                      if (!expandable) return NOTHING;
                      const built = pod.containers.map((container) =>
                        node(
                          () => ({ kind: "container", id: JSON.stringify([context, namespace, pod.name, container]), depth: 3, context, namespace, pod, container }),
                          `${text} ${container.toLowerCase()}`,
                          false,
                          () => NOTHING,
                        ),
                      );
                      return { rows: built.flatMap((one) => one.rows), matched: built.some((one) => one.matched) };
                    },
                  );
                }),
            );
          }),
      );
    }).rows,
  ];
}

/** The index of the row above `index` one level up, or -1 at the top. */
export function parentRow(rows: readonly TreeRow[], index: number): number {
  const depth = rows[index]?.depth ?? 0;
  for (let at = index - 1; at >= 0; at--) {
    if ((rows[at]?.depth ?? 0) < depth) return at;
  }
  return -1;
}

/** Whether a row expands and collapses: a context, a namespace, a pod of several containers. */
export function expandable(row: TreeRow): boolean {
  switch (row.kind) {
    case "context":
    case "namespace":
      return true;
    case "pod":
      return row.expandable;
    case "container":
    case "note":
      return false;
    default: {
      const unknown: never = row;
      return unknown;
    }
  }
}

/** What a pod's or a container's menu holds. */
export type PodAction = "shell" | "logs" | "forward" | "files" | "openAll";

/** A pod's or a container's menu, in order: Shell, View logs, Forward a port… (through the
 *  person's own `kubectl` only, `forward`), Files (a host's, `files`), and on a pod of a
 *  workload, Open all pods of it. Other rows have none. */
export function podActions(row: TreeRow, can: { readonly forward: boolean; readonly files: boolean }): PodAction[] {
  switch (row.kind) {
    case "pod":
    case "container": {
      const actions: PodAction[] = ["shell", "logs"];
      if (can.forward) actions.push("forward");
      if (can.files) actions.push("files");
      if (row.kind === "pod" && row.pod.owner !== null) actions.push("openAll");
      return actions;
    }
    case "context":
    case "namespace":
    case "note":
      return [];
    default: {
      const unknown: never = row;
      return unknown;
    }
  }
}

/** The pod a pod's or a container's row opens: a pod's in its default container, a container's
 *  in it. */
export function rowTarget(
  row: Extract<TreeRow, { kind: "pod" | "container" }>,
  session: ContainerSessionItem,
): PodTab {
  return {
    context: row.context,
    namespace: row.namespace,
    pod: row.pod.name,
    container: row.kind === "container" ? row.container : null,
    session,
  };
}

/** The workload a pod belongs to, among its namespace's, which gives "Open all" its selector;
 *  `null` when it belongs to none listed. */
export function workloadOf(tree: PodTree, context: string, namespace: string, owner: PodOwnerItem | null): WorkloadItem | null {
  if (owner === null) return null;
  return (tree.workloads.get(namespaceId(context, namespace)) ?? []).find((workload) => workload.kind === owner.kind && workload.name === owner.name) ?? null;
}

/** How many of a workload's pods are running, of its namespace's listed pods: what "Open all"
 *  opens and its question counts. */
export function runningOf(tree: PodTree, context: string, namespace: string, owner: PodOwnerItem): number {
  const listing = tree.pods.get(namespaceId(context, namespace));
  if (listing?.kind !== "loaded") return 0;
  return listing.items.filter((pod) => pod.phase === "running" && pod.owner?.kind === owner.kind && pod.owner.name === owner.name).length;
}
