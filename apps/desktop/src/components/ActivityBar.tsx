import { useTranslation } from "react-i18next";
import { shownKeys } from "../keymap";
import type { SidePanel } from "../sidePanel";
import { Icon } from "./Icons";

/** The views of the side panel, one button each; the active one is pressed. Pressing it again
 *  hides the panel. Settings sits at the bottom and opens their tab. */
export function ActivityBar({
  panel,
  settingsOpen,
  onToggle,
  onSettings,
}: {
  panel: SidePanel;
  settingsOpen: boolean;
  onToggle: () => void;
  onSettings: () => void;
}) {
  const { t } = useTranslation("shell");
  const label = t("views.connections");
  const settings = t("settings.title");
  return (
    <nav className="activity-bar" aria-label={t("activityBar")}>
      <button
        type="button"
        className="activity-button"
        aria-label={label}
        title={shownKeys("toggle_side_panel") === "" ? label : t("withShortcut", { label, shortcut: shownKeys("toggle_side_panel") })}
        aria-pressed={panel.kind === "connections"}
        aria-controls="connections-panel"
        onClick={onToggle}
      >
        <Icon name="connections" size="lg" />
      </button>
      <button
        type="button"
        className="activity-button activity-bottom"
        aria-label={settings}
        title={shownKeys("open_settings") === "" ? settings : t("withShortcut", { label: settings, shortcut: shownKeys("open_settings") })}
        aria-pressed={settingsOpen}
        onClick={onSettings}
      >
        <Icon name="settings" size="lg" />
      </button>
    </nav>
  );
}
