import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { SessionStateItem, WindowItem } from "../bindings";
import { type Agreed, exchangesLine } from "../keyExchange";
import { hasFiles, sessionOf, type Tab, type Tabs } from "../connections";
import { badgeClass, environmentName } from "../environment";
import { QUIET_MS } from "../finish";
import { canReconnect, isTrouble, sayText, sessionDot, shortState, stateText } from "../sessionState";
import { tabLabel } from "../tabs";
import { isWatched, type Tell, type Tells } from "../tell";
import { outsideWindow } from "../windows";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";

/** How far the pointer moves before a press on a tab becomes a drag, in CSS pixels. */
const DRAG_DISTANCE = 4;

/** Scrolls the strip as little as shows the whole tab, its close button too. */
const bringIntoSight = (tab: Element | null) => tab?.scrollIntoView({ block: "nearest", inline: "nearest" });

type Drag = { readonly id: number; readonly x: number; readonly moving: boolean; readonly to: number | null };

/** The strip of tabs, one per session (SSH-20, SSH-23, WORK-1): each named by the person's name
 *  for it, else the server's title when the settings allow it, else its connection's; the
 *  session's state written beside the name while it is not connected. A middle click closes a
 *  tab; dragging one reorders it; its menu (right click, the menu key or Shift+F10) renames,
 *  duplicates, reconnects a session that is disconnected or failed, moves it to another window
 *  or a new one (as dropping it outside the window does, SSH-41), shows or hides the server's
 *  files beside the terminal (SSH-53), and closes. A split tab is given as its focused pane
 *  (`stripTabs`): what the menu says and does is that pane's, but for what is the whole tab's. The arrows move between tabs; with Shift they move the tab. It draws
 *  no tablist while there is no tab: an empty one is a list of nothing to assistive technology. */
export function TabStrip({
  tabs,
  states,
  exchanges,
  remoteTitles,
  onActivate,
  onClose,
  onCloseOthers,
  onRename,
  onDuplicate,
  onReconnect,
  tells,
  tellOfTab,
  onToggleTell,
  onToggleFiles,
  onMove,
  onSplit,
  onLocalShellBeside,
  onTile,
  onContainers,
  onPods,
  splitTabs,
  windows,
  onMoveToWindow,
  onLog,
  groupMenu,
  gridMenu,
  groupOfTab,
}: {
  tabs: Tabs;
  /** Each session's state, as the core announced it. */
  states: ReadonlyMap<number, SessionStateItem>;
  /** The settings let a server's title name its tab. */
  /** The key exchange each hop of each session agreed (AUTH-10). */
  exchanges: ReadonlyMap<number, Agreed>;
  remoteTitles: boolean;
  onActivate: (id: number) => void;
  onClose: (id: number) => void;
  onCloseOthers: (id: number) => void;
  onRename: (id: number) => void;
  onDuplicate: (id: number) => void;
  /** Connects the tab's session again: offered only when it is disconnected or failed. */
  onReconnect: (id: number) => void;
  /** What the person asked to be told about each session, or was told (SSH-307). */
  tells: Tells;
  /** The one mark of a tab, from all its panes. */
  tellOfTab: (id: number) => Tell | null;
  /** Asks to be told when the session of the tab's focused pane finishes, or no longer. */
  onToggleTell: (id: number) => void;
  /** Shows or hides the files panel beside the terminal of the tab's focused pane. */
  onToggleFiles: (id: number) => void;
  onMove: (id: number, to: number) => void;
  /** Splits the tab's focused pane beside it (`row`) or below it (`column`), SSH-40. */
  onSplit: (id: number, direction: "row" | "column") => void;
  /** Opens a shell of this computer in a pane beside the tab's focused pane (SSH-108). */
  onLocalShellBeside: (id: number) => void;
  /** Lays a split tab's panes out as an even grid. */
  onTile: (id: number) => void;
  /** Shows its host's containers beside the tab's focused pane (SSH-95). */
  onContainers: (id: number) => void;
  /** Shows its host's Kubernetes beside the tab's focused pane (SSH-100). */
  onPods: (id: number) => void;
  /** The tabs that are split into panes. */
  splitTabs: ReadonlySet<number>;
  /** The app's other windows, which a tab can be moved to. */
  windows: readonly WindowItem[];
  /** Moves the tab, its session kept, to the window `to`, or to a new one (`null`). */
  onMoveToWindow: (id: number, to: string | null) => void;
  /** Opens or closes the connection log of the session of the tab's focused pane (SSH-156). */
  onLog: (id: number) => void;
  /** The menu's items for input groups (SSH-43): a new group, joining one, leaving. */
  groupMenu: (id: number) => MenuItem[];
  /** The menu's items for a grid (SSH-138): gathering the tabs, spreading it, its rows and
   *  columns in the input group. */
  gridMenu: (id: number) => MenuItem[];
  /** The input group a session of the tab is in, if any: the tab says it too. */
  groupOfTab: (id: number) => number | null;
}) {
  const { t } = useTranslation("shell");
  const [menu, setMenu] = useState<{ readonly tab: Tab; readonly x: number; readonly y: number } | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const strip = useRef<HTMLDivElement>(null);

  // The tab that comes to the front is brought into sight when the tabs do not fit (SSH-378).
  // In sight, it stays there as it grows, as when its state is written beside its name, and as the
  // strip narrows with the window (SSH-384). A strip the person scrolled away from it stays where
  // they left it.
  useLayoutEffect(() => {
    const box = strip.current;
    const front = box?.querySelector<HTMLElement>('[data-active="true"]');
    if (!box || !front) return;
    let shownAt = 0;
    const show = () => {
      bringIntoSight(front);
      shownAt = box.scrollLeft;
    };
    show();
    let width = front.offsetWidth;
    let room = box.offsetWidth;
    const observer = new ResizeObserver(() => {
      const start = front.getBoundingClientRect().left - box.getBoundingClientRect().left;
      // Not moved since it was shown: a tab wider than the strip counts too.
      const inSight = box.scrollLeft === shownAt || (start >= 0 && start + width <= room);
      width = front.offsetWidth;
      room = box.offsetWidth;
      if (inSight) show();
    });
    observer.observe(front);
    observer.observe(box);
    return () => observer.disconnect();
  }, [tabs.active]);

  // Dragging a tab moves it to where the pointer is over the strip.
  useEffect(() => {
    if (!drag) return;
    const onMovePointer = (event: PointerEvent) => {
      const moving = drag.moving || Math.abs(event.clientX - drag.x) > DRAG_DISTANCE;
      let to: number | null = null;
      if (moving) {
        const over = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-tab-index]");
        if (over) {
          const index = Number(over.dataset.tabIndex);
          const box = over.getBoundingClientRect();
          to = event.clientX < box.left + box.width / 2 ? index : index + 1;
        }
      }
      if (moving !== drag.moving || to !== drag.to) setDrag({ ...drag, moving, to });
    };
    const onUp = (event: PointerEvent) => {
      if (drag.moving && outsideWindow(event.clientX, event.clientY, window.innerWidth, window.innerHeight)) {
        onMoveToWindow(drag.id, null);
      } else if (drag.moving && drag.to !== null) {
        const from = tabs.tabs.findIndex((tab) => tab.id === drag.id);
        onMove(drag.id, drag.to > from ? drag.to - 1 : drag.to);
      }
      setDrag(null);
    };
    window.addEventListener("pointermove", onMovePointer);
    window.addEventListener("pointerup", onUp);
    return () => {
      window.removeEventListener("pointermove", onMovePointer);
      window.removeEventListener("pointerup", onUp);
    };
  });

  if (tabs.tabs.length === 0) return <div className="tab-strip tab-strip-empty" />;

  const menuItems = (tab: Tab): MenuItem[] => [
    { id: "rename", label: t("tabs.rename"), onSelect: () => onRename(tab.id) },
    { id: "duplicate", label: t("tabs.duplicate"), onSelect: () => onDuplicate(tab.id) },
    { id: "splitRight", label: t("panes.splitRight"), onSelect: () => onSplit(tab.id, "row") },
    { id: "splitDown", label: t("panes.splitDown"), onSelect: () => onSplit(tab.id, "column") },
    { id: "localShellBeside", label: t("localShell.beside"), onSelect: () => onLocalShellBeside(tab.id) },
    ...groupMenu(tab.id),
    { id: "tile", label: t("panes.tile"), disabled: !splitTabs.has(tab.id), onSelect: () => onTile(tab.id) },
    ...gridMenu(tab.id),
    { id: "containers", label: t("containers.menu"), disabled: tab.quick !== null || tab.container !== null || tab.pod !== null || tab.protocol !== "ssh", onSelect: () => onContainers(tab.id) },
    { id: "pods", label: t("pods.menu"), disabled: tab.quick !== null || tab.container !== null || tab.pod !== null || tab.protocol !== "ssh", onSelect: () => onPods(tab.id) },
    {
      id: "reconnect",
      label: t("tabs.reconnect"),
      disabled: !canReconnect(sessionStateOf(tab)),
      onSelect: () => onReconnect(tab.id),
    },
    // Only of a session that is connected: there is nothing else to wait for (SSH-307).
    isWatched(tells, sessionOf(tab) ?? -1)
      ? { id: "tell", label: t("tell.stop"), onSelect: () => onToggleTell(tab.id) }
      : { id: "tell", label: t("tell.ask"), disabled: sessionStateOf(tab)?.state !== "connected", onSelect: () => onToggleTell(tab.id) },
    { id: "moveToNewWindow", label: t("tabs.moveToNewWindow"), disabled: !movable(tab), onSelect: () => onMoveToWindow(tab.id, null) },
    ...windows.map((other) => ({
      id: `moveTo:${other.label}`,
      label: t("tabs.moveToWindow", { title: other.title }),
      disabled: !movable(tab),
      onSelect: () => onMoveToWindow(tab.id, other.label),
    })),
    { id: "log", label: t("log.menu"), disabled: sessionOf(tab) === null, onSelect: () => onLog(tab.id) },
    {
      id: "files",
      label: tab.filesPanel ? t("tabs.hideFiles") : t("tabs.showFiles"),
      disabled: !hasFiles(tab) || tab.session.kind === "noTerminal",
      onSelect: () => onToggleFiles(tab.id),
    },
    { id: "closeOthers", label: t("tabs.closeOthers"), disabled: tabs.tabs.length < 2, onSelect: () => onCloseOthers(tab.id) },
    { id: "close", label: t("tabs.closeTab"), onSelect: () => onClose(tab.id) },
  ];
  /** Only an open session moves: one still opening, or refused, stays. */
  const movable = (tab: Tab) => tab.session.kind === "open";
  const sessionStateOf = (tab: Tab): SessionStateItem | undefined => {
    const session = sessionOf(tab);
    return session === null ? undefined : states.get(session);
  };
  // In the next frame, once the terminal shown has taken the focus. By then another key can have
  // brought another tab to the front: the focus, and the strip with it, never go back to this one.
  // A tab moved with its keys has the focus already, so the focus alone would not bring it back.
  const focusTab = (id: number) =>
    requestAnimationFrame(() => {
      const label = document.getElementById(`tab-${id}`);
      if (label?.getAttribute("aria-selected") !== "true") return;
      label.focus();
      bringIntoSight(label.closest(".tab"));
    });

  const onKey = (event: React.KeyboardEvent, tab: Tab, index: number) => {
    const step = event.key === "ArrowRight" ? 1 : event.key === "ArrowLeft" ? -1 : 0;
    if (step !== 0) {
      event.preventDefault();
      if (event.shiftKey) {
        onMove(tab.id, index + step);
        focusTab(tab.id);
      } else {
        const next = tabs.tabs[(index + step + tabs.tabs.length) % tabs.tabs.length];
        if (next) {
          onActivate(next.id);
          focusTab(next.id);
        }
      }
    } else if (event.key === "Home" || event.key === "End") {
      event.preventDefault();
      const next = event.key === "Home" ? tabs.tabs[0] : tabs.tabs[tabs.tabs.length - 1];
      if (next) {
        onActivate(next.id);
        focusTab(next.id);
      }
    } else if (event.key === "ContextMenu" || (event.shiftKey && event.key === "F10")) {
      event.preventDefault();
      const box = event.currentTarget.getBoundingClientRect();
      setMenu({ tab, x: box.left, y: box.bottom });
    }
  };

  return (
    <div ref={strip} className="tab-strip" role="tablist" aria-label={t("tabs.label")} data-dragging={drag?.moving || undefined}>
      {tabs.tabs.map((tab, index) => {
        const active = tab.id === tabs.active;
        const name = tabLabel(tab, remoteTitles);
        const close = t("tabs.close", { name });
        const session = sessionOf(tab);
        const state = session === null ? undefined : states.get(session);
        const stateLine = state ? stateText(state) : null;
        const short = state ? shortState(state) : tab.session.kind === "opening" ? { key: "session.short.opening" } : null;
        const dot = tab.session.kind === "noTerminal" ? null : sessionDot(state, tab.session.kind === "opening");
        const inGroup = groupOfTab(tab.id);
        const stated = stateLine ? t("tabs.withState", { name, state: sayText(t, stateLine) }) : name;
        // The key exchange of each hop, and whether it is post-quantum (AUTH-10).
        const agreed = session === null ? null : exchangesLine(t, exchanges.get(session)?.hops ?? []);
        const line = agreed === null ? stated : t("tabs.withKeyExchange", { title: stated, exchanges: agreed });
        const tell = tellOfTab(tab.id);
        const title = tell === null ? line : t("tell.withTitle", { title: line, tell: t(tellText(tell).long, { seconds: String(QUIET_MS / 1000) }) });
        // Said once: the mark of a lost connection says what the state beside the name would.
        const saidByMark = tell?.kind === "told" && tell.what === "lost" && state?.state === "disconnected" && state.reason.kind === "lost";
        const dropBefore = drag?.moving && drag.to === index;
        const dropAfter = drag?.moving && drag.to === index + 1 && index === tabs.tabs.length - 1;
        return (
          <div
            key={tab.id}
            className="tab"
            data-active={active}
            data-tab-index={index}
            data-drop={dropBefore ? "before" : dropAfter ? "after" : undefined}
            onContextMenu={(event) => {
              event.preventDefault();
              setMenu({ tab, x: event.clientX, y: event.clientY });
            }}
          >
            <button
              type="button"
              role="tab"
              id={`tab-${tab.id}`}
              className="tab-label"
              aria-selected={active}
              aria-controls={`tab-panel-${tab.id}`}
              tabIndex={active ? 0 : -1}
              title={title}
              onClick={() => onActivate(tab.id)}
              onKeyDown={(event) => onKey(event, tab, index)}
              onPointerDown={(event) => {
                if (event.button === 0) setDrag({ id: tab.id, x: event.clientX, moving: false, to: null });
              }}
              onAuxClick={(event) => {
                if (event.button === 1) onClose(tab.id);
              }}
            >
              {/* A dot on its icon only while it is connected (green) or connecting (amber), as in
                  the tree (SSH-196); its state is said in words beside it and in its name. */}
              <span className="session-icon">
                <Icon name={state && isTrouble(state) ? "error" : tab.session.kind === "noTerminal" ? "folder" : "session"} />
                {dot !== null && <span className="status-dot" data-dot={dot} />}
              </span>
              <span className="tab-name">{name}</span>
              {/* Its environment type, always as text (SSH-131): never by color alone. */}
              {tab.environment && <span className={badgeClass(tab.environment)}>{environmentName(t, tab.environment.name)}</span>}
              {/* The input group it is in, as text and with its marker (SSH-43, WORK-4). */}
              {inGroup !== null && (
                <span className="badge tone-blue group-mark" data-group={inGroup}>
                  <Icon name="inputGroup" />
                  <span>{t("groups.short", { group: String(inGroup) })}</span>
                </span>
              )}
              {/* What the person asked to be told, or was told and has not looked at (SSH-307). */}
              {tell !== null && <TellMark tell={tell} />}
              {short && !saidByMark && <span className={state && isTrouble(state) ? "tab-state tab-state-trouble" : "tab-state"}>{t(short.key)}</span>}
            </button>
            <button
              type="button"
              className="icon-button tab-close"
              aria-label={close}
              title={close}
              onClick={() => onClose(tab.id)}
            >
              <Icon name="close" />
            </button>
          </div>
        );
      })}
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("tabs.actions", { name: tabLabel(menu.tab, remoteTitles) })}
          items={menuItems(menu.tab)}
          onClose={() => setMenu(null)}
        />
      )}
    </div>
  );
}

/** The words of a tab's mark: the ones it shows, and the whole sentence its tooltip says. Quiet is
 *  never called finished: the output stopped, and that is all that is known. */
function tellText(tell: Tell): { readonly short: string | null; readonly long: string; readonly tone: string } {
  switch (tell.kind) {
    case "watching":
      return { short: null, long: "tell.watching", tone: "" };
    case "told":
      switch (tell.what) {
        case "finished":
          return { short: "tell.finished", long: "tell.finishedLong", tone: "tone-green" };
        case "quiet":
          return { short: "tell.quiet", long: "tell.quietLong", tone: "tone-amber" };
        case "lost":
          return { short: "tell.lost", long: "tell.lostLong", tone: "tone-red" };
        default: {
          const unknown: never = tell.what;
          return unknown;
        }
      }
    default: {
      const unknown: never = tell;
      return unknown;
    }
  }
}

/** A tab's mark: a bell alone while the person waits to be told, and with its words once there is
 *  something to tell. */
function TellMark({ tell }: { tell: Tell }) {
  const { t } = useTranslation("shell");
  const text = tellText(tell);
  return text.short === null ? (
    <span className="tab-watched" role="img" aria-label={t(text.long)} data-tell={tell.kind}>
      <Icon name="tell" />
    </span>
  ) : (
    <span className={`badge ${text.tone} tab-told`} data-tell={tell.kind === "told" ? tell.what : undefined}>
      <Icon name="tell" />
      <span>{t(text.short)}</span>
    </span>
  );
}
