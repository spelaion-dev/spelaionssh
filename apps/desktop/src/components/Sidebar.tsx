import { useTranslation } from "react-i18next";
import { SHORTCUTS, shortcutText } from "../shortcuts";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icons";

/** The side panel's connections view, empty until the app reads the configuration. */
export function Sidebar({ onHide }: { onHide: () => void }) {
  const { t } = useTranslation("shell");
  const hide = t("sidePanel.hide");
  return (
    <aside id="connections-panel" className="sidebar" aria-labelledby="connections-title">
      <div className="sidebar-header">
        <h2 id="connections-title" className="sidebar-title">
          {t("views.connections")}
        </h2>
        <button
          type="button"
          className="icon-button"
          aria-label={hide}
          title={t("withShortcut", { label: hide, shortcut: shortcutText(SHORTCUTS.toggleSidePanel) })}
          onClick={onHide}
        >
          <Icon name="hideSidePanel" />
        </button>
      </div>
      <EmptyState title={t("connections.emptyTitle")} text={t("connections.emptyText")} />
    </aside>
  );
}
