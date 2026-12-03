import { useTranslation } from "react-i18next";
import { SHORTCUTS, shortcutText } from "../shortcuts";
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
        title={t("withShortcut", { label, shortcut: shortcutText(SHORTCUTS.toggleSidePanel) })}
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
        title={t("withShortcut", { label: settings, shortcut: shortcutText(SHORTCUTS.openSettings) })}
        aria-pressed={settingsOpen}
        onClick={onSettings}
      >
        <Icon name="settings" size="lg" />
      </button>
    </nav>
  );
}
