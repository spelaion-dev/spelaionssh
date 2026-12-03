import { useTranslation } from "react-i18next";
import { SHORTCUTS, shortcutText } from "../shortcuts";
import type { SidePanel, View } from "../sidePanel";
import { Icon } from "./Icons";

/** The views of the side panel, one button each; the active one is pressed. Pressing it again
 *  hides the panel. Transfers says how many still have work to do (SSH-55). Settings sits at
 *  the bottom and opens their tab. */
export function ActivityBar({
  panel,
  settingsOpen,
  activeTransfers,
  runningForwards,
  onPress,
  onSettings,
}: {
  panel: SidePanel;
  settingsOpen: boolean;
  activeTransfers: number;
  /** How many forwards are opening or listening (SSH-68). */
  runningForwards: number;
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
  const settings = t("settings.title");
  return (
    <nav className="activity-bar" aria-label={t("activityBar")}>
      <button
        type="button"
        className="activity-button"
        aria-label={label}
        title={t("withShortcut", { label, shortcut: shortcutText(SHORTCUTS.toggleSidePanel) })}
        aria-pressed={panel.kind === "connections"}
        aria-controls="connections-panel"
        onClick={() => onPress("connections")}
      >
        <Icon name="connections" size="lg" />
      </button>
      <button
        type="button"
        className="activity-button"
        aria-label={transfers}
        title={transfers}
        aria-pressed={panel.kind === "transfers"}
        aria-controls="transfers-panel"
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
        title={forwards}
        aria-pressed={panel.kind === "forwards"}
        aria-controls="forwards-panel"
        onClick={() => onPress("forwards")}
      >
        <Icon name="forwards" size="lg" />
        {runningForwards > 0 && (
          <span className="activity-count" aria-hidden="true">
            {runningForwards > 99 ? "99+" : runningForwards}
          </span>
        )}
      </button>
      <button
        type="button"
        className="activity-button activity-bottom"
        aria-label={settings}
        title={t("withShortcut", { label: settings, shortcut: shortcutText(SHORTCUTS.openSettings) })}
        aria-pressed={settingsOpen}
        onClick={onSettings}
      >
        <Icon name="settings" size="lg" />
      </button>
    </nav>
  );
}
