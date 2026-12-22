import { type KeyboardEvent, type MouseEvent, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, type ContainerSessionItem, commands, type WorkloadItem } from "../bindings";
import { startPod } from "../clusters";
import { movedSelection } from "../connections";
import { countedKey } from "../counted";
import { environmentName } from "../environment";
import { errorText } from "../errorText";
import { shownKeys } from "../keymap";
import {
  expandable,
  type Listing,
  namespaceId,
  newTree,
  parentRow,
  podActions,
  podId,
  type PodTree,
  rowTarget,
  runningOf,
  type TreeNote,
  type TreeRequest,
  type TreeRow,
  treeAnswered,
  treeAsked,
  treeRefreshed,
  treeRequests,
  treeRows,
  treeToggled,
  workloadOf,
} from "../podTree";
import { hostOf, podKey, type PodsOf, type PodTab, portOf, workloadKindKey } from "../pods";
import { LIST_KEYS } from "../shortcuts";
import type { OpenIn } from "./ContainersPanel";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";
import { Segmented } from "./Segmented";

type PodRow = Extract<TreeRow, { kind: "pod" | "container" }>;

/** A Kubernetes browser (SSH-100, SSH-101, SSH-262, CONT-7, CONT-8, CONT-9): a host's, beside
 *  its session's terminal, through the host's own `kubectl`, or the person's clusters, in the
 *  side panel, through the settings' `kubectl`. One tree: contexts (clusters), their namespaces,
 *  a namespace's pods with their phase and their workload, and a pod's containers when it has
 *  several, each level asked the first time it is expanded; a filter over what it shows. A
 *  double click (or Enter) opens a pod's shell; its menu (right click, the menu key or
 *  Shift+F10) opens its shell, its logs, a host's pod's files (SSH-105), forwards a port through
 *  the person's own `kubectl`, and opens every running pod of its workload, each in a pane of
 *  one tab, in one input group, asking first on a server whose environment type is guarded
 *  (ADR-009). It shows and opens: nothing edits, deletes or deploys (ADR-015). Escape closes the
 *  panel. */
export function PodsPanel({
  of,
  onOpenPod,
  onFiles,
  onOpenAll,
  onClose,
}: {
  /** Whose `kubectl`: a host's tab (its connection, its name and whether its type is guarded),
   *  or the person's own. */
  of: PodsOf;
  /** Opens a pod's session; says why it did not open, or `null`. */
  onOpenPod: (pod: PodTab, where: OpenIn) => Promise<CommandError | null>;
  /** Opens the files of a pod's container, through the host's `kubectl` (SSH-105): a host's
   *  panel only, since this computer's pods have no files view yet. */
  onFiles?: (pod: PodTab, where: OpenIn) => void;
  /** Opens every running pod of `workload` in one tab of panes, in one input group; `agreed`:
   *  the person was asked. Says why it did not open, or `null`. */
  onOpenAll: (context: string, namespace: string, workload: WorkloadItem, agreed: boolean) => Promise<CommandError | null>;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const key = podKey(hostOf(of));
  const guardedType = hostOf(of).guardedType;
  // A cluster entry's view starts open at its context and namespace, its pod selected (SSH-199);
  // the person may browse on from there.
  const start = of.kind === "cluster" ? of.opened : null;
  const startPending = useRef(start !== null);
  const [tree, setTree] = useState<PodTree>(() => newTree(start === null ? null : { context: start.context, namespace: start.namespace }));
  const [selected, setSelected] = useState<string | null>(start === null ? null : namespaceId(start.context, start.namespace));
  const [filter, setFilter] = useState("");
  const treeRef = useRef<HTMLUListElement>(null);
  const [menu, setMenu] = useState<{ readonly row: PodRow; readonly x: number; readonly y: number } | null>(null);
  const [forwarding, setForwarding] = useState<{
    readonly context: string;
    readonly namespace: string;
    readonly pod: string;
    readonly toPort: string;
    readonly port: string;
  } | null>(null);
  const [asking, setAsking] = useState<{ readonly context: string; readonly namespace: string; readonly workload: WorkloadItem; readonly running: number } | null>(null);
  const [openIn, setOpenIn] = useState<OpenIn>("pane");
  const [notice, setNotice] = useState<{ readonly trouble: boolean; readonly text: string } | null>(null);
  // Answers to listings asked before "Ask again" are dropped.
  const generation = useRef(0);
  useEffect(
    () => () => {
      generation.current += 1;
    },
    [],
  );

  // Each level is asked the first time it is expanded, and again after "Ask again".
  useEffect(() => {
    const requests = treeRequests(tree);
    if (requests.length === 0) return;
    const asked = generation.current;
    setTree((current) => requests.reduce(treeAsked, current));
    for (const request of requests) {
      void ask(request).then(([listing, workloads]) => {
        if (asked === generation.current) setTree((current) => treeAnswered(current, request, listing, workloads));
      });
    }
  }, [tree]);

  /** One listing of `kubectl`, and a namespace's workloads with its pods: without them, its pods
   *  still show, only "Open all pods of" has nothing to open. */
  const ask = async (request: TreeRequest): Promise<[Listing<string> | Listing<PodRow["pod"]>, readonly WorkloadItem[]]> => {
    const listing = <T,>(result: { status: "ok"; data: T[] } | { status: "error"; error: CommandError }): Listing<T> =>
      result.status === "ok" ? { kind: "loaded", items: result.data } : { kind: "failed", error: result.error };
    switch (request.kind) {
      case "contexts":
        return [listing(await commands.hostKubeContexts(key)), []];
      case "namespaces":
        return [listing(await commands.hostKubeNamespaces(key, request.context)), []];
      case "pods": {
        const [pods, workloads] = await Promise.all([
          commands.hostKubePods(key, request.context, request.namespace),
          commands.hostKubeWorkloads(key, request.context, request.namespace),
        ]);
        return [listing(pods), workloads.status === "ok" ? workloads.data : []];
      }
      default: {
        const unknown: never = request;
        return unknown;
      }
    }
  };

  // A cluster entry's pod is selected once its namespace is listed.
  useEffect(() => {
    if (!startPending.current || start === null) return;
    const id = namespaceId(start.context, start.namespace);
    const pods = tree.pods.get(id);
    if (pods === undefined || pods.kind === "loading") return;
    startPending.current = false;
    if (pods.kind !== "loaded") return;
    const pod = startPod(pods.items, tree.workloads.get(id) ?? [], start.pods);
    if (pod) setSelected(podId(start.context, start.namespace, pod.name));
  }, [tree]);

  const rows = useMemo(() => treeRows(tree, filter), [tree, filter]);
  const found = rows.findIndex((row) => row.id === selected);
  const index = found >= 0 ? found : 0;
  const current: TreeRow | undefined = rows[index];
  const rowElementId = (at: number) => `${id}-row-${at}`;

  const select = (at: number) => {
    const row = rows[at];
    if (row) setSelected(row.id);
  };
  const toggle = (row: TreeRow, open?: boolean) => setTree((now) => treeToggled(now, row.id, open));

  const where = (): OpenIn => (of.kind === "host" ? openIn : "tab");
  const open = async (row: PodRow, session: ContainerSessionItem) => {
    setNotice(null);
    const error = await onOpenPod(rowTarget(row, session), where());
    if (error !== null) setNotice({ trouble: true, text: errorText(t, "open", error) });
  };
  const openAll = async (context: string, namespace: string, workload: WorkloadItem, agreed: boolean) => {
    setNotice(null);
    const error = await onOpenAll(context, namespace, workload, agreed);
    if (error !== null) setNotice({ trouble: true, text: errorText(t, "open", error) });
  };
  /** "Open all pods of", after the question on a guarded server. */
  const askOrOpenAll = (row: PodRow) => {
    const workload = workloadOf(tree, row.context, row.namespace, row.pod.owner);
    if (workload === null) return;
    const running = runningOf(tree, row.context, row.namespace, workload);
    if (running === 0) return;
    if (guardedType !== null) setAsking({ context: row.context, namespace: row.namespace, workload, running });
    else void openAll(row.context, row.namespace, workload, false);
  };

  /** What a double click or Enter does: a pod's or a container's shell, or a level opened or
   *  closed. */
  const activate = (row: TreeRow) => {
    switch (row.kind) {
      case "context":
      case "namespace":
        toggle(row);
        return;
      case "pod":
      case "container":
        void open(row, "shell");
        return;
      case "note":
        return;
      default: {
        const unknown: never = row;
        return unknown;
      }
    }
  };

  const menuItems = (row: PodRow): MenuItem[] =>
    podActions(row, { forward: key === null, files: of.kind === "host" && onFiles !== undefined }).map((action): MenuItem => {
      switch (action) {
        case "shell":
          return { id: action, label: t("containers.shell"), onSelect: () => void open(row, "shell") };
        case "logs":
          return { id: action, label: t("pods.viewLogs"), onSelect: () => void open(row, "logs") };
        case "forward":
          return {
            id: action,
            label: t("pods.forward.action"),
            onSelect: () => setForwarding({ context: row.context, namespace: row.namespace, pod: row.pod.name, toPort: "", port: "" }),
          };
        case "files":
          return { id: action, label: t("containers.files"), onSelect: () => onFiles?.(rowTarget(row, "shell"), openIn) };
        case "openAll": {
          const workload = workloadOf(tree, row.context, row.namespace, row.pod.owner);
          const running = workload === null ? 0 : runningOf(tree, row.context, row.namespace, workload);
          return {
            id: action,
            label: t("pods.openAllOf", { name: row.pod.owner?.name ?? "" }),
            disabled: running === 0,
            separatorBefore: true,
            onSelect: () => askOrOpenAll(row),
          };
        }
        default: {
          const unknown: never = action;
          return unknown;
        }
      }
    });

  const menuAt = (row: TreeRow, x: number, y: number) => {
    if (row.kind === "pod" || row.kind === "container") setMenu({ row, x, y });
  };

  const onTreeKey = (event: KeyboardEvent<HTMLUListElement>) => {
    const moved = movedSelection(event.key, index, rows.length);
    if (moved !== null) {
      event.preventDefault();
      select(moved);
      return;
    }
    if (!current) return;
    if (event.key === "ArrowRight") {
      event.preventDefault();
      const next = rows[index + 1];
      if (expandable(current) && !("expanded" in current && current.expanded)) toggle(current, true);
      else if (next && next.depth > current.depth) select(index + 1);
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      if ("expanded" in current && current.expanded && tree.expanded.has(current.id)) toggle(current, false);
      else {
        const parent = parentRow(rows, index);
        if (parent >= 0) select(parent);
      }
    } else if (event.key === LIST_KEYS.open) {
      event.preventDefault();
      activate(current);
    } else if (event.key === LIST_KEYS.menu || (event.shiftKey && event.key === LIST_KEYS.menuWithShift)) {
      event.preventDefault();
      const box = document.getElementById(rowElementId(index))?.getBoundingClientRect();
      menuAt(current, box ? box.left + box.width / 2 : 0, box ? box.bottom : 0);
    }
  };

  const onPanelKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === "Escape" && !event.defaultPrevented && asking === null && forwarding === null && menu === null) {
      event.preventDefault();
      onClose();
    }
  };

  /** Forwards the form's local port to the pod's port, through the person's own `kubectl`. */
  const forward = async () => {
    if (!forwarding) return;
    const toPort = portOf(forwarding.toPort, 1);
    const port = portOf(forwarding.port === "" ? "0" : forwarding.port, 0);
    if (toPort === null || port === null) return;
    setForwarding(null);
    setNotice(null);
    const result = await commands.forwardPodPort(forwarding.context, forwarding.namespace, forwarding.pod, toPort, port);
    setNotice(
      result.status === "ok"
        ? { trouble: false, text: t("pods.forward.started", { pod: forwarding.pod, port: String(toPort) }) }
        : { trouble: true, text: errorText(t, "open", result.error) },
    );
  };

  const noteText = (note: TreeNote): string => {
    switch (note.kind) {
      case "loading":
        switch (note.what) {
          case "contexts":
            return t(key === null ? "pods.loadingLocal" : "pods.loading");
          case "namespaces":
            return t("pods.loadingNamespaces");
          case "pods":
            return t("pods.loadingPods");
          default: {
            const unknown: never = note.what;
            return unknown;
          }
        }
      case "failed":
        return errorText(t, "open", note.error);
      case "none":
        switch (note.what) {
          case "contexts":
            return t(key === null ? "pods.noContextsLocal" : "pods.noContexts");
          case "namespaces":
            return t("pods.noNamespaces");
          case "pods":
            return t("pods.noPods");
          default: {
            const unknown: never = note.what;
            return unknown;
          }
        }
      default: {
        const unknown: never = note;
        return unknown;
      }
    }
  };

  /** A row's content after its chevron: its icon, its name and what goes with it. */
  const rowContent = (row: TreeRow) => {
    switch (row.kind) {
      case "context":
        return (
          <>
            <Icon name="pods" />
            <span className="connection-text">
              <span className="connection-name">{row.context}</span>
            </span>
          </>
        );
      case "namespace":
        return (
          <>
            <Icon name={row.expanded ? "folderOpen" : "folder"} />
            <span className="connection-text">
              <span className="connection-name">{row.namespace}</span>
            </span>
          </>
        );
      case "pod":
        return (
          <>
            <Icon name="containers" />
            <span className="pods-text">
              <span className="connection-name pods-name">{row.pod.name}</span>
              {row.pod.owner !== null && (
                <span className="pods-owner">{t("pods.owner", { kind: t(workloadKindKey(row.pod.owner)), name: row.pod.owner.name })}</span>
              )}
            </span>
            <span className={row.pod.phase === "running" ? "badge tone-green" : "badge tone-neutral"}>{t(`pods.phase.${row.pod.phase}`)}</span>
          </>
        );
      case "container":
        return (
          <>
            <Icon name="session" />
            <span className="connection-text">
              <span className="connection-name pods-name">{row.container}</span>
            </span>
          </>
        );
      case "note":
        return (
          <>
            {row.note.kind === "failed" && <Icon name="error" />}
            <span className="connection-text">
              <span className="connection-name">{noteText(row.note)}</span>
            </span>
          </>
        );
      default: {
        const unknown: never = row;
        return unknown;
      }
    }
  };

  const rowTitle = (row: TreeRow): string | undefined => {
    switch (row.kind) {
      case "context":
        return row.context;
      case "namespace":
        return row.namespace;
      case "pod":
        return row.pod.name;
      case "container":
        return row.container;
      case "note":
        return noteText(row.note);
      default: {
        const unknown: never = row;
        return unknown;
      }
    }
  };

  const hostName = of.kind === "host" ? of.tab.name : "";
  const header = (
    <>
      <button
        type="button"
        className="icon-button"
        aria-label={t("pods.refresh")}
        title={t("pods.refresh")}
        onClick={() => {
          generation.current += 1;
          setTree(treeRefreshed);
        }}
      >
        <Icon name="reached" />
      </button>
      {of.kind === "host" ? (
        <button type="button" className="icon-button" aria-label={t("pods.close")} title={t("pods.close")} onClick={onClose}>
          <Icon name="close" />
        </button>
      ) : (
        <button
          type="button"
          className="icon-button"
          aria-label={t("sidePanel.hide")}
          title={shownKeys("toggle_side_panel") === "" ? t("sidePanel.hide") : t("withShortcut", { label: t("sidePanel.hide"), shortcut: shownKeys("toggle_side_panel") })}
          onClick={onClose}
        >
          <Icon name="hideSidePanel" />
        </button>
      )}
    </>
  );
  const forwardTo = forwarding ? portOf(forwarding.toPort, 1) : null;
  const forwardFrom = forwarding ? portOf(forwarding.port === "" ? "0" : forwarding.port, 0) : null;
  const content = (
    <>
      <input
        className="input"
        type="search"
        aria-label={t("pods.filter")}
        placeholder={t("pods.filter")}
        value={filter}
        onChange={(event) => setFilter(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            if (current) setSelected(current.id);
            treeRef.current?.focus();
          }
        }}
      />
      {rows.length === 0 ? (
        <p className="containers-note">{t("pods.noMatch")}</p>
      ) : (
        <ul
          ref={treeRef}
          className="pods-tree"
          role="tree"
          tabIndex={0}
          aria-label={t("pods.tree")}
          aria-activedescendant={current ? rowElementId(index) : undefined}
          onKeyDown={onTreeKey}
        >
          {rows.map((row, at) => (
            <li
              key={row.id}
              id={rowElementId(at)}
              // The indent is the row's depth, a value only the page knows: a custom property.
              ref={(element) => element?.style.setProperty("--depth", String(row.depth))}
              role="treeitem"
              aria-level={row.depth + 1}
              aria-selected={at === index}
              aria-expanded={expandable(row) && "expanded" in row ? row.expanded : undefined}
              className={
                row.kind === "note" && row.note.kind === "failed"
                  ? "tree-row pods-row pods-trouble"
                  : row.kind === "note"
                    ? "tree-row pods-row pods-note"
                    : row.kind === "pod" && row.pod.owner !== null
                      ? "tree-row pods-row pods-owned"
                      : "tree-row pods-row"
              }
              title={rowTitle(row)}
              onClick={() => {
                select(at);
                if (row.kind === "context" || row.kind === "namespace") toggle(row);
              }}
              onDoubleClick={() => {
                if (row.kind === "pod" || row.kind === "container") activate(row);
              }}
              onContextMenu={(event: MouseEvent) => {
                event.preventDefault();
                select(at);
                menuAt(row, event.clientX, event.clientY);
              }}
            >
              {expandable(row) && "expanded" in row ? (
                <span
                  className="pods-chevron"
                  aria-hidden="true"
                  onClick={(event) => {
                    if (row.kind !== "pod") return;
                    event.stopPropagation();
                    select(at);
                    toggle(row);
                  }}
                >
                  <Icon name={row.expanded ? "chevronOpen" : "chevronClosed"} />
                </span>
              ) : (
                <span className="tree-spacer" aria-hidden="true" />
              )}
              {rowContent(row)}
            </li>
          ))}
        </ul>
      )}
      {notice !== null && (
        <p className={notice.trouble ? "containers-note containers-trouble" : "containers-note"} role={notice.trouble ? "alert" : "status"}>
          <Icon name={notice.trouble ? "error" : "info"} />
          <span>{notice.text}</span>
        </p>
      )}
      {of.kind === "host" && (
        <div className="containers-actions">
          <div className="containers-open-in">
            <span aria-hidden="true">{t("containers.openIn")}</span>
            <Segmented<OpenIn>
              label={t("containers.openIn")}
              value={openIn}
              options={[
                ["pane", t("containers.inPane")],
                ["tab", t("containers.inTab")],
              ]}
              onChange={setOpenIn}
            />
          </div>
        </div>
      )}
    </>
  );
  const dialogs = (
    <>
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("pods.actions", { name: menu.row.kind === "container" ? `${menu.row.pod.name}/${menu.row.container}` : menu.row.pod.name })}
          items={menuItems(menu.row)}
          onClose={() => setMenu(null)}
        />
      )}
      {asking && (
        <Dialog title={t(countedKey("pods.ask.title", asking.running), { count: String(asking.running), name: asking.workload.name })} size="sm" onCancel={() => setAsking(null)}>
          <p className="dialog-text">{t(countedKey("pods.ask.body", asking.running), { count: String(asking.running) })}</p>
          <p className="dialog-warning" role="alert">
            <Icon name="error" />
            <span>{t(countedKey("pods.ask.guarded", asking.running), { host: hostName, type: guardedType ? environmentName(t, guardedType) : "" })}</span>
          </p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setAsking(null)}>
              {t("dialog.cancel")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                setAsking(null);
                void openAll(asking.context, asking.namespace, asking.workload, true);
              }}
            >
              {t(countedKey("pods.ask.confirm", asking.running), { count: String(asking.running) })}
            </button>
          </div>
        </Dialog>
      )}
      {forwarding && (
        <Dialog title={t("pods.forward.title", { pod: forwarding.pod })} size="sm" onCancel={() => setForwarding(null)}>
          <form
            className="form"
            noValidate
            onSubmit={(event) => {
              event.preventDefault();
              void forward();
            }}
          >
            <div className="field">
              <label htmlFor={`${id}-to-port`}>{t("pods.forward.toPort")}</label>
              <input
                id={`${id}-to-port`}
                className="input"
                inputMode="numeric"
                autoComplete="off"
                data-autofocus
                value={forwarding.toPort}
                onChange={(event) => setForwarding({ ...forwarding, toPort: event.target.value })}
              />
            </div>
            <div className="field">
              <label htmlFor={`${id}-port`}>{t("pods.forward.port")}</label>
              <input
                id={`${id}-port`}
                className="input"
                inputMode="numeric"
                autoComplete="off"
                value={forwarding.port}
                onChange={(event) => setForwarding({ ...forwarding, port: event.target.value })}
              />
              <p className="field-help">{t("pods.forward.portHelp")}</p>
            </div>
            <div className="dialog-actions">
              <button type="button" className="button" onClick={() => setForwarding(null)}>
                {t("dialog.cancel")}
              </button>
              <button type="submit" className="button button-primary" disabled={forwardTo === null || forwardFrom === null}>
                {t("pods.forward.confirm")}
              </button>
            </div>
          </form>
        </Dialog>
      )}
    </>
  );
  switch (of.kind) {
    case "host":
      return (
        <aside className="containers-panel pods-panel" aria-label={t("pods.title", { name: hostName })} onKeyDown={onPanelKey}>
          <div className="containers-header">
            <h3 className="containers-heading">{t("pods.heading")}</h3>
            {header}
          </div>
          {content}
          {dialogs}
        </aside>
      );
    case "cluster":
      // A cluster entry's view of the side panel, named after it.
      return (
        <aside id="kubernetes-panel" className="sidebar pods-panel" aria-labelledby={`${id}-title`} onKeyDown={onPanelKey}>
          <div className="sidebar-header">
            <h2 id={`${id}-title`} className="sidebar-title">
              {t("clusters.panelTitle", { name: of.opened.name })}
            </h2>
            {header}
          </div>
          <div className="containers-side">{content}</div>
          {dialogs}
        </aside>
      );
    case "local":
      // A view of the side panel, as this machine's containers are.
      return (
        <aside id="kubernetes-panel" className="sidebar pods-panel" aria-labelledby={`${id}-title`} onKeyDown={onPanelKey}>
          <div className="sidebar-header">
            <h2 id={`${id}-title`} className="sidebar-title">
              {t("views.kubernetes")}
            </h2>
            {header}
          </div>
          <div className="containers-side">{content}</div>
          {dialogs}
        </aside>
      );
    default: {
      const unknown: never = of;
      return unknown;
    }
  }
}
