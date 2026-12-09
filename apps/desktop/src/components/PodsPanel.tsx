import { type KeyboardEvent, type ReactElement, useEffect, useId, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, type ContainerSessionItem, commands, type PodItem, type WorkloadItem } from "../bindings";
import { environmentName } from "../environment";
import { errorText } from "../errorText";
import { shownKeys } from "../keymap";
import { startWorkload } from "../clusters";
import { hostOf, podKey, type PodsOf, type PodTab, podsFiltered, portOf, workloadKindKey } from "../pods";
import type { OpenIn } from "./ContainersPanel";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

type Listing<T> =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly items: readonly T[] }
  | { readonly kind: "failed"; readonly message: string };

/** A Kubernetes browser (SSH-100, SSH-101, CONT-7, CONT-8): a host's, beside its session's
 *  terminal, through the host's own `kubectl`, or the person's clusters, in the side panel,
 *  through the settings' `kubectl`. A context and a namespace to choose, their workloads and a
 *  workload's pods with their state as text, and a filter over both lists. A pod opens its
 *  shell or its logs, a host's pod its files (SSH-105), and through the person's own `kubectl`
 *  forwards a port here; "Open all" opens every running pod of a workload, each in a pane of
 *  one tab, in one input group, and asks first on a server whose environment type is guarded (ADR-009). It shows and opens:
 *  nothing edits, deletes or deploys (ADR-015). The arrows move in a list, Enter opens the
 *  shell (or, in the workloads, opens all), Escape closes the panel. */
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
  /** Opens the files of a pod's default container, through the host's `kubectl` (SSH-105): a
   *  host's panel only, since this computer's pods have no files view yet. */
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
  // A cluster entry's view starts at its context, namespace and pods (SSH-199); the person may
  // browse on from there.
  const start = of.kind === "cluster" ? of.opened : null;
  const startPending = useRef(start !== null);
  const [filter, setFilter] = useState("");
  const podList = useRef<HTMLUListElement>(null);
  const loadingKey = key === null ? "pods.loadingLocal" : "pods.loading";
  const [forwarding, setForwarding] = useState<{ readonly pod: string; readonly toPort: string; readonly port: string } | null>(null);
  const [contexts, setContexts] = useState<Listing<string>>({ kind: "loading" });
  const [context, setContext] = useState<string | null>(start?.context ?? null);
  const [namespaces, setNamespaces] = useState<Listing<string>>({ kind: "loading" });
  const [namespace, setNamespace] = useState<string | null>(start?.namespace ?? null);
  const [workloads, setWorkloads] = useState<Listing<WorkloadItem>>({ kind: "loading" });
  const [workload, setWorkload] = useState(0);
  const [pods, setPods] = useState<Listing<PodItem>>({ kind: "loading" });
  const [pod, setPod] = useState(0);
  const [openIn, setOpenIn] = useState<OpenIn>("pane");
  const [asking, setAsking] = useState(false);
  const [notice, setNotice] = useState<{ readonly trouble: boolean; readonly text: string } | null>(null);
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
      // An entry's context is kept even when the kubeconfig does not list it: `kubectl` then
      // says so, rather than another cluster being shown in its place.
      setContext((current) =>
        current !== null && (result.data.includes(current) || current === start?.context) ? current : (result.data[0] ?? null),
      );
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
        current !== null && (result.data.includes(current) || current === start?.namespace)
          ? current
          : result.data.includes("default")
            ? "default"
            : (result.data[0] ?? null),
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
      const first = startPending.current && start !== null && result.status === "ok";
      setWorkload(first ? startWorkload(result.data, start.pods) : 0);
      if (first) startPending.current = false;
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

  const shownPods = useMemo(() => (pods.kind === "loaded" ? podsFiltered(pods.items, filter) : []), [pods, filter]);
  const currentPod: PodItem | undefined = shownPods[Math.min(pod, shownPods.length - 1)];
  // "Open all" opens every running pod of the workload, whatever the filter shows.
  const running = pods.kind === "loaded" ? pods.items.filter((candidate) => candidate.phase === "running").length : 0;

  const openPod = async (session: ContainerSessionItem) => {
    if (!currentPod || context === null || namespace === null) return;
    setNotice(null);
    const error = await onOpenPod({ context, namespace, pod: currentPod.name, container: null, session }, of.kind === "host" ? openIn : "tab");
    if (error !== null) setNotice({ trouble: true, text: errorText(t, "open", error) });
  };
  const openAll = async (agreed: boolean) => {
    if (!current || context === null || namespace === null) return;
    setNotice(null);
    const error = await onOpenAll(context, namespace, current, agreed);
    if (error !== null) setNotice({ trouble: true, text: errorText(t, "open", error) });
  };

  /** Forwards the form's local port to the pod's port, through the person's own `kubectl`. */
  const forward = async () => {
    if (!forwarding || context === null || namespace === null) return;
    const toPort = portOf(forwarding.toPort, 1);
    const port = portOf(forwarding.port === "" ? "0" : forwarding.port, 0);
    if (toPort === null || port === null) return;
    setForwarding(null);
    setNotice(null);
    const result = await commands.forwardPodPort(context, namespace, forwarding.pod, toPort, port);
    setNotice(
      result.status === "ok"
        ? { trouble: false, text: t("pods.forward.started", { pod: forwarding.pod, port: String(toPort) }) }
        : { trouble: true, text: errorText(t, "open", result.error) },
    );
  };

  /** "Open all", after the question on a guarded server. */
  const askOrOpenAll = () => {
    if (!current || running === 0) return;
    if (guardedType !== null) setAsking(true);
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

  const hostName = of.kind === "host" ? of.tab.name : "";
  const header = (
    <>
      <button type="button" className="icon-button" aria-label={t("pods.refresh")} title={t("pods.refresh")} onClick={() => setAsked((n) => n + 1)}>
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
  const content = contexts.kind === "failed" ? (
    note(contexts, loadingKey, key !== null ? "pods.noContexts" : "pods.noContextsLocal", () => <></>)
  ) : (
    <>
      {select("pods.context", contexts, context, (value) => {
        setContext(value);
        setNamespace(null);
      })}
      {select("pods.namespace", namespaces, namespace, setNamespace)}
      {namespaces.kind === "failed" && note(namespaces, loadingKey, "pods.noNamespaces", () => <></>)}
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
                className="containers-row pods-row"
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
        <button type="button" className="button button-primary" disabled={!current || running === 0} onClick={askOrOpenAll}>
          {t("pods.openAll", { count: String(running) })}
        </button>
      </div>
      <h4 className="pods-subheading">{current ? t("pods.podsOf", { name: current.name }) : t("pods.pods")}</h4>
      <input
        className="field-input containers-filter"
        type="search"
        aria-label={t("pods.filter")}
        placeholder={t("pods.filter")}
        value={filter}
        onChange={(event) => {
          setFilter(event.target.value);
          setPod(0);
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            podList.current?.focus();
          }
        }}
      />
      {note(pods, "pods.loadingPods", "pods.noPods", () =>
        shownPods.length === 0 ? (
          <p className="containers-note">{t("pods.noMatch")}</p>
        ) : (
          <ul
            ref={podList}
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
                className="containers-row pods-row"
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
        ),
      )}
      {notice !== null && (
        <p className={notice.trouble ? "containers-note containers-trouble" : "containers-note"} role={notice.trouble ? "alert" : "status"}>
          <Icon name={notice.trouble ? "error" : "info"} />
          <span>{notice.text}</span>
        </p>
      )}
      <div className="containers-actions">
        <button type="button" className="button" disabled={!currentPod} onClick={() => void openPod("shell")}>
          {t("containers.shell")}
        </button>
        <button type="button" className="button" disabled={!currentPod} onClick={() => void openPod("logs")}>
          {t("containers.logs")}
        </button>
        {key === null && (
          <button
            type="button"
            className="button"
            disabled={!currentPod}
            onClick={() => currentPod && setForwarding({ pod: currentPod.name, toPort: "", port: "" })}
          >
            {t("pods.forward.action")}
          </button>
        )}
        {of.kind === "host" && onFiles && (
          <button
            type="button"
            className="button"
            disabled={!currentPod}
            onClick={() => currentPod && context !== null && namespace !== null && onFiles({ context, namespace, pod: currentPod.name, container: null, session: "shell" }, openIn)}
          >
            {t("containers.files")}
          </button>
        )}
        {of.kind === "host" && (
          <label className="containers-open-in">
            <span>{t("containers.openIn")}</span>
            <select className="field-input" value={openIn} onChange={(event) => setOpenIn(event.target.value === "tab" ? "tab" : "pane")}>
              <option value="pane">{t("containers.inPane")}</option>
              <option value="tab">{t("containers.inTab")}</option>
            </select>
          </label>
        )}
      </div>
    </>
  );
  const dialogs = (
    <>
      {asking && current && (
        <Dialog title={t("pods.ask.title", { count: String(running), name: current.name })} size="sm" onCancel={() => setAsking(false)}>
          <p className="dialog-text">{t("pods.ask.body", { count: String(running) })}</p>
          <p className="dialog-warning" role="alert">
            <Icon name="error" />
            <span>{t("pods.ask.guarded", { host: hostName, type: guardedType ? environmentName(t, guardedType) : "" })}</span>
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
