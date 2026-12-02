import { useTranslation } from "react-i18next";
import { SHORTCUTS, shortcutText } from "../shortcuts";
import type { SidePanel } from "../sidePanel";
import { Icon } from "./Icons";

/** The views of the side panel, one button each; the active one is pressed. Pressing it again
 *  hides the panel. */
export function ActivityBar({ panel, onToggle }: { panel: SidePanel; onToggle: () => void }) {
  const { t } = useTranslation("shell");
  const label = t("views.connections");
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
    </nav>
  );
}
