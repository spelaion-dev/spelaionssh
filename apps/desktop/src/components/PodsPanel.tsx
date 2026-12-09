import { type KeyboardEvent, type ReactElement, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, type ContainerSessionItem, commands, type PodItem, type WorkloadItem } from "../bindings";
import type { Tab } from "../connections";
import { environmentName } from "../environment";
import { errorText } from "../errorText";
import { type PodTab, workloadKindKey } from "../pods";
import type { OpenIn } from "./ContainersPanel";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

type Listing<T> =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly items: readonly T[] }
  | { readonly kind: "failed"; readonly message: string };

/** A host's Kubernetes beside its session's terminal (SSH-100, CONT-8), through the host's own
 *  `kubectl`: a context and a namespace to choose, their workloads, and a workload's pods. A
 *  pod opens its shell, its logs or its files (SSH-105); "Open all" opens every running pod of a workload, each in a
 *  pane of one tab, in one input group, and asks first on a server whose environment type is
 *  guarded (ADR-009). Escape closes the panel. */
export function PodsPanel({
  tab,
  onOpenPod,
  onFiles,
  onOpenAll,
  onClose,
}: {
  /** The host's tab: its connection, its name and whether its type is guarded. */
  tab: Tab;
  /** Opens a pod's session; says why it did not open, or `null`. */
  onOpenPod: (pod: PodTab, where: OpenIn) => Promise<CommandError | null>;
  /** Opens the files of a pod's default container, through the host's `kubectl`. */
  onFiles: (pod: PodTab, where: OpenIn) => void;
  /** Opens every running pod of `workload` in one tab of panes, in one input group; `agreed`:
   *  the person was asked. Says why it did not open, or `null`. */
  onOpenAll: (context: string, namespace: string, workload: WorkloadItem, agreed: boolean) => Promise<CommandError | null>;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const key = tab.key;
  const [contexts, setContexts] = useState<Listing<string>>({ kind: "loading" });
  const [context, setContext] = useState<string | null>(null);
  const [namespaces, setNamespaces] = useState<Listing<string>>({ kind: "loading" });
  const [namespace, setNamespace] = useState<string | null>(null);
  const [workloads, setWorkloads] = useState<Listing<WorkloadItem>>({ kind: "loading" });
  const [workload, setWorkload] = useState(0);
  const [pods, setPods] = useState<Listing<PodItem>>({ kind: "loading" });
  const [pod, setPod] = useState(0);
  const [openIn, setOpenIn] = useState<OpenIn>("pane");
  const [asking, setAsking] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [asked, setAsked] = useState(0);

  const failed = (error: CommandError) => ({ kind: "failed", message: errorText(t, "open", error) }) as const;

  // Each listing is asked again when what it depends on changes; a late answer to an older
  // question is dropped.
  useEffect(() => {
    let live = true;
    setContexts({ kind: "loading" });
    void commands.hostKubeContexts(key).then((result) => {
      if (!live) return;
      if (result.status === "error") {
        setContexts(failed(result.error));
        return;
      }
      setContexts({ kind: "loaded", items: result.data });
      setContext((current) => (current !== null && result.data.includes(current) ? current : (result.data[0] ?? null)));
    });
    return () => {
      live = false;
    };
  }, [key, asked]);
  useEffect(() => {
    if (context === null) return;
    let live = true;
    setNamespaces({ kind: "loading" });
    void commands.hostKubeNamespaces(key, context).then((result) => {
      if (!live) return;
      if (result.status === "error") {
        setNamespaces(failed(result.error));
        return;
      }
      setNamespaces({ kind: "loaded", items: result.data });
      setNamespace((current) =>
        current !== null && result.data.includes(current) ? current : result.data.includes("default") ? "default" : (result.data[0] ?? null),
      );
    });
    return () => {
      live = false;
    };
  }, [key, context, asked]);
  useEffect(() => {
    if (context === null || namespace === null) return;
    let live = true;
    setWorkloads({ kind: "loading" });
    void commands.hostKubeWorkloads(key, context, namespace).then((result) => {
      if (!live) return;
      setWorkloads(result.status === "ok" ? { kind: "loaded", items: result.data } : failed(result.error));
      setWorkload(0);
    });
    return () => {
      live = false;
    };
  }, [key, context, namespace, asked]);

  const shownWorkloads = workloads.kind === "loaded" ? workloads.items : [];
  const current: WorkloadItem | undefined = shownWorkloads[Math.min(workload, shownWorkloads.length - 1)];
  useEffect(() => {
    if (context === null || namespace === null || !current) {
      setPods({ kind: "loaded", items: [] });
      return;
    }
    let live = true;
    setPods({ kind: "loading" });
    void commands.hostKubePods(key, context, namespace, current.selector).then((result) => {
      if (!live) return;
      setPods(result.status === "ok" ? { kind: "loaded", items: result.data } : failed(result.error));
      setPod(0);
    });
    return () => {
      live = false;
    };
  }, [key, context, namespace, current?.kind, current?.name, asked]);

  const shownPods = pods.kind === "loaded" ? pods.items : [];
  const currentPod: PodItem | undefined = shownPods[Math.min(pod, shownPods.length - 1)];
  const running = shownPods.filter((candidate) => candidate.phase === "running").length;

  const openPod = async (session: ContainerSessionItem) => {
    if (!currentPod || context === null || namespace === null) return;
    setNotice(null);
    const error = await onOpenPod({ context, namespace, pod: currentPod.name, container: null, session }, openIn);
    if (error !== null) setNotice(errorText(t, "open", error));
  };
  const openAll = async (agreed: boolean) => {
    if (!current || context === null || namespace === null) return;
    setNotice(null);
    const error = await onOpenAll(context, namespace, current, agreed);
    if (error !== null) setNotice(errorText(t, "open", error));
  };

  /** "Open all", after the question on a guarded server. */
  const askOrOpenAll = () => {
    if (!current || running === 0) return;
    if (tab.guardedType !== null) setAsking(true);
    else void openAll(false);
  };

  /** The arrows move in a list; Enter does its first action. */
  const listKeys = (count: number, select: (change: (index: number) => number) => void, enter: () => void) => (event: KeyboardEvent<HTMLUListElement>) => {
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        select((index) => Math.min(index + 1, Math.max(count - 1, 0)));
        return;
      case "ArrowUp":
        event.preventDefault();
        select((index) => Math.max(index - 1, 0));
        return;
      case "Home":
        event.preventDefault();
        select(() => 0);
        return;
      case "End":
        event.preventDefault();
        select(() => Math.max(count - 1, 0));
        return;
      case "Enter":
        event.preventDefault();
        enter();
        return;
      default:
        return;
    }
  };

  const note = <T,>(listing: Listing<T>, loading: string, none: string, list: () => ReactElement) => {
    switch (listing.kind) {
      case "loading":
        return <p className="containers-note">{t(loading)}</p>;
      case "failed":
        return (
          <p className="containers-note containers-trouble" role="alert">
            <Icon name="error" />
            <span>{listing.message}</span>
          </p>
        );
      case "loaded":
        return listing.items.length === 0 ? <p className="containers-note">{t(none)}</p> : list();
      default: {
        const unknown: never = listing;
        return unknown;
      }
    }
  };

  const select = (label: string, listing: Listing<string>, value: string | null, onChange: (value: string) => void) => (
    <label className="containers-open-in pods-choice">
      <span>{t(label)}</span>
      <select
        className="field-input"
        aria-label={t(label)}
        value={value ?? ""}
        disabled={listing.kind !== "loaded" || listing.items.length === 0}
        onChange={(event) => onChange(event.target.value)}
      >
        {(listing.kind === "loaded" ? listing.items : []).map((item) => (
          <option key={item} value={item}>
            {item}
          </option>
        ))}
      </select>
    </label>
  );

  const onPanelKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === "Escape" && !asking) {
      event.preventDefault();
      onClose();
    }
  };

  return (
    <aside className="containers-panel pods-panel" aria-label={t("pods.title", { name: tab.name })} onKeyDown={onPanelKey}>
      <div className="containers-header">
        <h3 className="containers-heading">{t("pods.heading")}</h3>
        <button type="button" className="icon-button" aria-label={t("pods.refresh")} title={t("pods.refresh")} onClick={() => setAsked((n) => n + 1)}>
          <Icon name="reached" />
        </button>
        <button type="button" className="icon-button" aria-label={t("pods.close")} title={t("pods.close")} onClick={onClose}>
          <Icon name="close" />
        </button>
      </div>
      {contexts.kind === "failed" ? (
        note(contexts, "pods.loading", "pods.noContexts", () => <></>)
      ) : (
        <>
          {select("pods.context", contexts, context, (value) => {
            setContext(value);
            setNamespace(null);
          })}
          {select("pods.namespace", namespaces, namespace, setNamespace)}
          {namespaces.kind === "failed" && note(namespaces, "pods.loading", "pods.noNamespaces", () => <></>)}
          <h4 className="pods-subheading">{t("pods.workloads")}</h4>
          {note(workloads, "pods.loadingWorkloads", "pods.noWorkloads", () => (
            <ul
              className="containers-list pods-list"
              role="listbox"
              tabIndex={0}
              aria-label={t("pods.workloads")}
              aria-activedescendant={current ? `${id}-w-${current.kind}-${current.name}` : undefined}
              onKeyDown={listKeys(shownWorkloads.length, setWorkload, askOrOpenAll)}
            >
              {shownWorkloads.map((item, index) => (
                <li
                  key={`${item.kind}-${item.name}`}
                  id={`${id}-w-${item.kind}-${item.name}`}
                  role="option"
                  aria-selected={item === current}
                  className="containers-row"
                  onClick={() => setWorkload(index)}
                >
                  <span className="containers-name">{item.name}</span>
                  <span className={item.ready === item.desired && item.desired > 0 ? "badge tone-green" : "badge tone-neutral"}>
                    {t("pods.ready", { ready: String(item.ready), desired: String(item.desired) })}
                  </span>
                  <span className="containers-image">{t(workloadKindKey(item))}</span>
                </li>
              ))}
            </ul>
          ))}
          <div className="containers-actions">
            <button
              type="button"
              className="button button-primary"
              disabled={!current || running === 0}
              onClick={askOrOpenAll}
            >
              {t("pods.openAll", { count: String(running) })}
            </button>
          </div>
          <h4 className="pods-subheading">{current ? t("pods.podsOf", { name: current.name }) : t("pods.pods")}</h4>
          {note(pods, "pods.loadingPods", "pods.noPods", () => (
            <ul
              className="containers-list pods-list"
              role="listbox"
              tabIndex={0}
              aria-label={t("pods.pods")}
              aria-activedescendant={currentPod ? `${id}-p-${currentPod.name}` : undefined}
              onKeyDown={listKeys(shownPods.length, setPod, () => void openPod("shell"))}
            >
              {shownPods.map((item, index) => (
                <li
                  key={item.name}
                  id={`${id}-p-${item.name}`}
                  role="option"
                  aria-selected={item === currentPod}
                  className="containers-row"
                  onClick={() => setPod(index)}
                  onDoubleClick={() => {
                    setPod(index);
                    void openPod("shell");
                  }}
                >
                  <span className="containers-name">{item.name}</span>
                  <span className={item.phase === "running" ? "badge tone-green" : "badge tone-neutral"}>{t(`pods.phase.${item.phase}`)}</span>
                  <span className="containers-image">{item.containers.join(", ")}</span>
                </li>
              ))}
            </ul>
          ))}
          {notice !== null && (
            <p className="containers-note containers-trouble" role="alert">
              <Icon name="error" />
              <span>{notice}</span>
            </p>
          )}
          <div className="containers-actions">
            <button type="button" className="button" disabled={!currentPod} onClick={() => void openPod("shell")}>
              {t("containers.shell")}
            </button>
            <button type="button" className="button" disabled={!currentPod} onClick={() => void openPod("logs")}>
              {t("containers.logs")}
            </button>
            <button
              type="button"
              className="button"
              disabled={!currentPod}
              onClick={() => currentPod && context !== null && namespace !== null && onFiles({ context, namespace, pod: currentPod.name, container: null, session: "shell" }, openIn)}
            >
              {t("containers.files")}
            </button>
            <label className="containers-open-in">
              <span>{t("containers.openIn")}</span>
              <select className="field-input" value={openIn} onChange={(event) => setOpenIn(event.target.value === "tab" ? "tab" : "pane")}>
                <option value="pane">{t("containers.inPane")}</option>
                <option value="tab">{t("containers.inTab")}</option>
              </select>
            </label>
          </div>
        </>
      )}
      {asking && current && (
        <Dialog title={t("pods.ask.title", { count: String(running), name: current.name })} size="sm" onCancel={() => setAsking(false)}>
          <p className="dialog-text">{t("pods.ask.body", { count: String(running) })}</p>
          <p className="dialog-warning" role="alert">
            <Icon name="error" />
            <span>{t("pods.ask.guarded", { host: tab.name, type: tab.guardedType ? environmentName(t, tab.guardedType) : "" })}</span>
          </p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setAsking(false)}>
              {t("dialog.cancel")}
            </button>
            <button
              type="button"
              className="button button-danger"
              onClick={() => {
                setAsking(false);
                void openAll(true);
              }}
            >
              {t("pods.ask.confirm", { count: String(running) })}
            </button>
          </div>
        </Dialog>
      )}
    </aside>
  );
}
