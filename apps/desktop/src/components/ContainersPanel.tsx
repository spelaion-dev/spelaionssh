import { type KeyboardEvent, useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type ContainerActionItem, type ContainerEngineItem, type ContainerItem, type ContainerSessionItem, type CommandError, commands, type HostContainersItem } from "../bindings";
import { type ContainersOf, type ContainerTab, confirmationsOf, filtered, placeOf, stateKey } from "../containers";
import { errorText } from "../errorText";
import { shownKeys } from "../keymap";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Segmented } from "./Segmented";

type Listing =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly host: HostContainersItem }
  | { readonly kind: "failed"; readonly message: string };

/** Where a container's session opens. */
export type OpenIn = "pane" | "tab";

/** A host's containers beside its session's terminal (SSH-95, CONT-1 to CONT-5), or this
 *  machine's own in the side panel (SSH-183, CONT-13): their state as text, a filter, and a
 *  shell, the logs, a host's container's files (SSH-97), start, stop and restart. A change asks
 *  first, twice on a server whose environment type is guarded. The arrows move in the list,
 *  Enter opens the shell, Escape closes the panel. This machine's open in a tab of their own. */
export function ContainersPanel({
  of,
  onOpen,
  onFiles,
  onClose,
}: {
  /** Whose: a host's tab (its connection, its name and whether its type is guarded), or this
   *  machine. */
  of: ContainersOf;
  /** Opens a container's session; says why it did not open, or `null`. */
  onOpen: (container: ContainerTab, where: OpenIn) => Promise<CommandError | null>;
  /** A host's container's files, in the explorer (SSH-97); this machine's have none yet. */
  onFiles?: (container: { readonly engine: ContainerEngineItem; readonly name: string }, where: OpenIn) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const panel = useRef<HTMLElement>(null);
  const filterField = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLUListElement>(null);
  const [listing, setListing] = useState<Listing>({ kind: "loading" });
  const [filter, setFilter] = useState("");
  const [selected, setSelected] = useState(0);
  const [openIn, setOpenIn] = useState<OpenIn>("pane");
  const [asking, setAsking] = useState<{ readonly action: ContainerActionItem; readonly name: string; readonly step: 1 | 2 } | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const hostKey = of.kind === "host" ? of.tab.key : null;
  const load = useCallback(async () => {
    const result = hostKey === null ? await commands.localContainers() : await commands.hostContainers(hostKey);
    setListing(
      result.status === "ok" ? { kind: "loaded", host: result.data } : { kind: "failed", message: errorText(t, "open", result.error) },
    );
  }, [hostKey, t]);
  useEffect(() => {
    void load();
  }, [load]);
  // The panel opened: the focus comes into it, on the filter while the list is not there yet.
  // A container's shell opened in a pane beside splits the tab, which mounts this panel again;
  // the new pane's terminal comes after it in the page and takes the focus back.
  useEffect(() => {
    filterField.current?.focus();
  }, []);
  // The listing arrived (or failed): the list takes the focus, but only from the panel itself
  // or from nowhere. A terminal that took it meanwhile keeps it: the listing of a panel mounted
  // again by a split arrives while the person types into the new shell (SSH-260).
  useEffect(() => {
    const focused = document.activeElement;
    if (focused === null || focused === document.body || panel.current?.contains(focused)) list.current?.focus();
  }, [listing.kind]);

  const engine = listing.kind === "loaded" && listing.host.kind === "listed" ? listing.host.engine : null;
  const shown = listing.kind === "loaded" && listing.host.kind === "listed" ? filtered(listing.host.containers, filter) : [];
  const current: ContainerItem | undefined = shown[Math.min(selected, shown.length - 1)];

  // This machine's containers are in the side panel, beside no session: they open in a tab.
  const where: OpenIn = of.kind === "host" ? openIn : "tab";
  const openNamed = async (name: string, session: ContainerSessionItem) => {
    if (!engine) return;
    setNotice(null);
    const error = await onOpen({ engine, name, session, on: placeOf(of) }, where);
    if (error !== null) setNotice(errorText(t, "open", error));
  };
  const open = (session: ContainerSessionItem) => {
    if (current) void openNamed(current.name, session);
  };
  const act = async (action: ContainerActionItem, name: string) => {
    if (!engine) return;
    setNotice(null);
    const result = hostKey === null ? await commands.localContainerAction(engine, name, action) : await commands.containerAction(hostKey, engine, name, action);
    if (result.status === "error") setNotice(errorText(t, "open", result.error));
    await load();
  };
  const confirm = () => {
    if (!asking) return;
    if (asking.step < confirmationsOf(of)) {
      setAsking({ ...asking, step: 2 });
      return;
    }
    setAsking(null);
    void act(asking.action, asking.name);
  };

  const onListKey = (event: KeyboardEvent<HTMLUListElement>) => {
    switch (event.key) {
      case "ArrowDown":
        event.preventDefault();
        setSelected((index) => Math.min(index + 1, Math.max(shown.length - 1, 0)));
        return;
      case "ArrowUp":
        event.preventDefault();
        setSelected((index) => Math.max(index - 1, 0));
        return;
      case "Home":
        event.preventDefault();
        setSelected(0);
        return;
      case "End":
        event.preventDefault();
        setSelected(Math.max(shown.length - 1, 0));
        return;
      case "Enter":
        event.preventDefault();
        open("shell");
        return;
      default:
        return;
    }
  };

  const body = () => {
    switch (listing.kind) {
      case "loading":
        return <p className="containers-note">{t(of.kind === "host" ? "containers.loading" : "containers.local.loading")}</p>;
      case "failed":
        return (
          <p className="containers-note containers-trouble" role="alert">
            <Icon name="error" />
            <span>{listing.message}</span>
          </p>
        );
      case "loaded":
        switch (listing.host.kind) {
          case "noEngine":
            return <p className="containers-note">{t(of.kind === "host" ? "containers.noEngine" : "containers.local.noEngine")}</p>;
          case "notAllowed":
            return (
              <p className="containers-note" role="status">
                {t("containers.notAllowed", { engine: listing.host.engine, message: listing.host.message })}
              </p>
            );
          case "listed":
            return shown.length === 0 ? (
              <p className="containers-note">{t(filter !== "" ? "containers.noMatch" : of.kind === "host" ? "containers.none" : "containers.local.none")}</p>
            ) : (
              <ul
                ref={list}
                className="containers-list"
                role="listbox"
                tabIndex={0}
                aria-label={t("containers.list")}
                aria-activedescendant={current ? `${id}-${current.id}` : undefined}
                onKeyDown={onListKey}
              >
                {shown.map((container, index) => {
                  const state = stateKey(container.state);
                  return (
                    <li
                      key={container.id}
                      id={`${id}-${container.id}`}
                      role="option"
                      aria-selected={container === current}
                      className="containers-row"
                      onClick={() => setSelected(index)}
                      onDoubleClick={() => void openNamed(container.name, "shell")}
                    >
                      <span className="containers-name">{container.name}</span>
                      <span className={container.state.state === "running" ? "badge tone-green" : "badge tone-neutral"}>
                        {t(state.key, { ...state.values })}
                      </span>
                      <span className="containers-image">{container.image}</span>
                    </li>
                  );
                })}
              </ul>
            );
          default: {
            const unknown: never = listing.host;
            return unknown;
          }
        }
      default: {
        const unknown: never = listing;
        return unknown;
      }
    }
  };

  const disabled = !engine || !current;
  const refresh = (
    <button type="button" className="icon-button" aria-label={t("containers.refresh")} title={t("containers.refresh")} onClick={() => void load()}>
      <Icon name="reached" />
    </button>
  );
  const onPanelKey = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === "Escape" && !asking) {
      event.preventDefault();
      onClose();
    }
  };
  const content = (
    <>
      <input
        ref={filterField}
        className="field-input containers-filter"
        type="search"
        aria-label={t("containers.filter")}
        placeholder={t("containers.filter")}
        value={filter}
        onChange={(event) => {
          setFilter(event.target.value);
          setSelected(0);
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            list.current?.focus();
          }
        }}
      />
      {body()}
      {notice !== null && (
        <p className="containers-note containers-trouble" role="alert">
          <Icon name="error" />
          <span>{notice}</span>
        </p>
      )}
      <div className="containers-actions">
        <button type="button" className="button button-primary" disabled={disabled} onClick={() => open("shell")}>
          {t("containers.shell")}
        </button>
        <button type="button" className="button" disabled={disabled} onClick={() => open("logs")}>
          {t("containers.logs")}
        </button>
        {of.kind === "host" && onFiles && (
          <button type="button" className="button" disabled={disabled} onClick={() => engine && current && onFiles({ engine, name: current.name }, openIn)}>
            {t("containers.files")}
          </button>
        )}
        {(["start", "stop", "restart"] as const).map((action) => (
          <button
            key={action}
            type="button"
            className="button"
            disabled={disabled}
            onClick={() => current && setAsking({ action, name: current.name, step: 1 })}
          >
            {t(`containers.${action}`)}
          </button>
        ))}
        {of.kind === "host" && (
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
        )}
      </div>
      {asking && (
        <Dialog title={t(`containers.ask.${asking.action}`, { name: asking.name })} size="sm" onCancel={() => setAsking(null)}>
          <p className="dialog-text">
            {asking.step === 2 && of.kind === "host"
              ? t("containers.ask.guarded", { name: asking.name, type: of.tab.guardedType ?? "" })
              : of.kind === "host"
                ? t("containers.ask.body", { name: asking.name, host: of.tab.name })
                : t("containers.local.body", { name: asking.name })}
          </p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setAsking(null)}>
              {t("dialog.cancel")}
            </button>
            <button type="button" className={asking.action === "start" ? "button button-primary" : "button button-danger"} onClick={confirm}>
              {t(`containers.${asking.action}`)}
            </button>
          </div>
        </Dialog>
      )}
    </>
  );
  switch (of.kind) {
    case "host":
      return (
        <aside ref={panel} className="containers-panel" aria-label={t("containers.title", { name: of.tab.name })} onKeyDown={onPanelKey}>
          <div className="containers-header">
            <h3 className="containers-heading">{t("containers.heading")}</h3>
            {refresh}
            <button type="button" className="icon-button" aria-label={t("containers.close")} title={t("containers.close")} onClick={onClose}>
              <Icon name="close" />
            </button>
          </div>
          {content}
        </aside>
      );
    case "local":
      // A view of the side panel, as the transfers and the forwards are.
      return (
        <aside ref={panel} id="containers-panel" className="sidebar" aria-labelledby={`${id}-title`} onKeyDown={onPanelKey}>
          <div className="sidebar-header">
            <h2 id={`${id}-title`} className="sidebar-title">
              {t("views.localContainers")}
            </h2>
            {refresh}
            <button
              type="button"
              className="icon-button"
              aria-label={t("sidePanel.hide")}
              title={shownKeys("toggle_side_panel") === "" ? t("sidePanel.hide") : t("withShortcut", { label: t("sidePanel.hide"), shortcut: shownKeys("toggle_side_panel") })}
              onClick={onClose}
            >
              <Icon name="hideSidePanel" />
            </button>
          </div>
          <div className="containers-side">{content}</div>
        </aside>
      );
    default: {
      const unknown: never = of;
      return unknown;
    }
  }
}
