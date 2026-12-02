import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ActivityBar } from "./components/ActivityBar";
import { EmptyState } from "./components/EmptyState";
import { Sidebar } from "./components/Sidebar";
import { TabStrip } from "./components/TabStrip";
import { matches, SHORTCUTS } from "./shortcuts";
import { CONNECTIONS, HIDDEN, type SidePanel, toggled } from "./sidePanel";

/** The window: the activity bar, the side panel, and the tab strip over the sessions. */
export default function App() {
  const { t } = useTranslation("shell");
  const [panel, setPanel] = useState<SidePanel>(CONNECTIONS);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !matches(event, SHORTCUTS.toggleSidePanel)) return;
      event.preventDefault();
      setPanel(toggled);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  return (
    <div className="app" data-side-panel={panel.kind}>
      <ActivityBar panel={panel} onToggle={() => setPanel(toggled)} />
      {panel.kind === "connections" && <Sidebar onHide={() => setPanel(HIDDEN)} />}
      <main className="main" aria-label={t("sessions.label")}>
        <TabStrip />
        <div className="workspace">
          <EmptyState icon="session" title={t("sessions.emptyTitle")} text={t("sessions.emptyText")} />
        </div>
      </main>
    </div>
  );
}
