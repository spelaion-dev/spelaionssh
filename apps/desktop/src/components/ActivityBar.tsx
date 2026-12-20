import { useState, type KeyboardEvent } from "react";
import { useTranslation } from "react-i18next";
import { shownKeys } from "../keymap";
import { rovingStop, rovingTarget } from "../roving";
import type { SidePanel, View } from "../sidePanel";
import { Icon } from "./Icons";

/** The bar's buttons, top to bottom. */
type Item = View | "settings";

/** The views of the side panel, one button each; the active one is pressed. Pressing it again
 *  hides the panel. Transfers says how many still have work to do (SSH-55). This machine's
 *  containers are there only where it has Docker or Podman (SSH-183). MCP agents shows what
 *  agents did (SSH-261), always, right above Settings, and how many proposals of connections
 *  wait for the person's review (SSH-276). Settings sits at the
 *  bottom and opens their tab. The bar is a toolbar with one tab stop (SSH-210): ↑ ↓ Home End
 *  move within it, and Tab leaves it for the side panel. */
export function ActivityBar({
  panel,
  settingsOpen,
  activeTransfers,
  runningForwards,
  localEngine,
  localKubectl,
  waitingProposals,
  onPress,
  onSettings,
}: {
  panel: SidePanel;
  settingsOpen: boolean;
  activeTransfers: number;
  /** How many forwards are opening or listening (SSH-68). */
  runningForwards: number;
  /** Whether this machine has a container engine: no button without one. */
  localEngine: boolean;
  /** This machine has the settings' `kubectl` (SSH-101): the person's clusters have a view. */
  localKubectl: boolean;
  /** How many agents' proposals of connections wait for the person's review (ADR-035): a mark
   *  on MCP agents while any do. */
  waitingProposals: number;
  onPress: (view: View) => void;
  onSettings: () => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const label = t("views.connections");
  const transfers =
    activeTransfers > 0
      ? t("views.transfersActive", { count: activeTransfers.toLocaleString(i18n.language) })
      : t("views.transfers");
  const forwards =
    runningForwards > 0
      ? t("views.forwardsRunning", { count: runningForwards.toLocaleString(i18n.language) })
      : t("forwards.title");
  const containers = t("views.localContainers");
  const kubernetes = t("views.kubernetes");
  const agents =
    waitingProposals > 0
      ? t("views.agentsProposals", { count: waitingProposals.toLocaleString(i18n.language) })
      : t("views.agents");
  const settings = t("settings.title");
  // The one tab stop: the button last focused, else the open view's, else the first.
  const [focused, setFocused] = useState<Item | null>(null);
  const items: Item[] = [
    "connections",
    "transfers",
    "forwards",
    ...(localEngine ? (["containers"] as const) : []),
    ...(localKubectl ? (["kubernetes"] as const) : []),
    "agents",
    "settings",
  ];
  const chosen: Item | null = settingsOpen ? "settings" : panel.kind === "hidden" ? null : panel.kind;
  const stop = rovingStop(items, focused, chosen);
  const tabStop = (item: Item) => ({
    tabIndex: item === stop ? 0 : -1,
    "data-item": item,
    onFocus: () => setFocused(item),
  });
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const buttons = [...event.currentTarget.querySelectorAll<HTMLButtonElement>(".activity-button")];
    const at = buttons.findIndex((button) => button === document.activeElement);
    const to = rovingTarget(event.key, at, buttons.length, "vertical");
    if (to === null) return;
    event.preventDefault();
    buttons[to]?.focus();
  };
  return (
    <div className="activity-bar" role="toolbar" aria-orientation="vertical" aria-label={t("activityBar")} onKeyDown={onKeyDown}>
      <button
        type="button"
        className="activity-button"
        aria-label={label}
        title={shownKeys("toggle_side_panel") === "" ? label : t("withShortcut", { label, shortcut: shownKeys("toggle_side_panel") })}
        aria-pressed={panel.kind === "connections"}
        aria-controls="connections-panel"
        {...tabStop("connections")}
        onClick={() => onPress("connections")}
      >
        <Icon name="connections" size="lg" />
      </button>
      <button
        type="button"
        className="activity-button"
        aria-label={transfers}
        title={shownKeys("transfers_panel") === "" ? transfers : t("withShortcut", { label: transfers, shortcut: shownKeys("transfers_panel") })}
        aria-pressed={panel.kind === "transfers"}
        aria-controls="transfers-panel"
        {...tabStop("transfers")}
        onClick={() => onPress("transfers")}
      >
        <Icon name="transfers" size="lg" />
        {activeTransfers > 0 && (
          <span className="activity-count" aria-hidden="true">
            {activeTransfers > 99 ? "99+" : activeTransfers}
          </span>
        )}
      </button>
      <button
        type="button"
        className="activity-button"
        aria-label={forwards}
        title={shownKeys("forwards_panel") === "" ? forwards : t("withShortcut", { label: forwards, shortcut: shownKeys("forwards_panel") })}
        aria-pressed={panel.kind === "forwards"}
        aria-controls="forwards-panel"
        {...tabStop("forwards")}
        onClick={() => onPress("forwards")}
      >
        <Icon name="forwards" size="lg" />
        {runningForwards > 0 && (
          <span className="activity-count" aria-hidden="true">
            {runningForwards > 99 ? "99+" : runningForwards}
          </span>
        )}
      </button>
      {localEngine && (
        <button
          type="button"
          className="activity-button"
          aria-label={containers}
          title={
            shownKeys("local_containers") === "" ? containers : t("withShortcut", { label: containers, shortcut: shownKeys("local_containers") })
          }
          aria-pressed={panel.kind === "containers"}
          aria-controls="containers-panel"
          {...tabStop("containers")}
          onClick={() => onPress("containers")}
        >
          <Icon name="containers" size="lg" />
        </button>
      )}
      {localKubectl && (
        <button
          type="button"
          className="activity-button"
          aria-label={kubernetes}
          title={
            shownKeys("kubernetes_panel") === "" ? kubernetes : t("withShortcut", { label: kubernetes, shortcut: shownKeys("kubernetes_panel") })
          }
          aria-pressed={panel.kind === "kubernetes"}
          aria-controls="kubernetes-panel"
          {...tabStop("kubernetes")}
          onClick={() => onPress("kubernetes")}
        >
          <Icon name="pods" size="lg" />
        </button>
      )}
      <button
        type="button"
        className="activity-button activity-bottom"
        aria-label={agents}
        title={shownKeys("agents_panel") === "" ? agents : t("withShortcut", { label: agents, shortcut: shownKeys("agents_panel") })}
        aria-pressed={panel.kind === "agents"}
        aria-controls="agents-panel"
        {...tabStop("agents")}
        onClick={() => onPress("agents")}
      >
        <Icon name="agents" size="lg" />
        {waitingProposals > 0 && (
          <span className="activity-count" aria-hidden="true">
            {waitingProposals > 99 ? "99+" : waitingProposals}
          </span>
        )}
      </button>
      <button
        type="button"
        className="activity-button"
        aria-label={settings}
        title={shownKeys("open_settings") === "" ? settings : t("withShortcut", { label: settings, shortcut: shownKeys("open_settings") })}
        aria-pressed={settingsOpen}
        {...tabStop("settings")}
        onClick={onSettings}
      >
        <Icon name="settings" size="lg" />
      </button>
    </div>
  );
}
