import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { ActivityBar } from "./components/ActivityBar";
import { EmptyState } from "./components/EmptyState";
import { Sidebar } from "./components/Sidebar";
import { TabStrip } from "./components/TabStrip";
import { closed, NO_TABS, opened, type Tabs } from "./connections";
import { matches, SHORTCUTS } from "./shortcuts";
import { CONNECTIONS, HIDDEN, type SidePanel, toggled } from "./sidePanel";

/** The window: the activity bar, the side panel, and the tab strip over the sessions. */
export default function App() {
  const { t } = useTranslation("shell");
  const [panel, setPanel] = useState<SidePanel>(CONNECTIONS);
  const [tabs, setTabs] = useState<Tabs>(NO_TABS);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented || !matches(event, SHORTCUTS.toggleSidePanel)) return;
      event.preventDefault();
      setPanel(toggled);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const active = tabs.tabs.find((tab) => tab.id === tabs.active);
  return (
    <div className="app" data-side-panel={panel.kind}>
      <ActivityBar panel={panel} onToggle={() => setPanel(toggled)} />
      {panel.kind === "connections" && (
        <Sidebar onHide={() => setPanel(HIDDEN)} onOpen={(connection) => setTabs((current) => opened(current, connection))} />
      )}
      <main className="main" aria-label={t("sessions.label")}>
        <TabStrip
          tabs={tabs}
          onActivate={(id) => setTabs((current) => ({ ...current, active: id }))}
          onClose={(id) => setTabs((current) => closed(current, id))}
        />
        <div className="workspace">
          {active ? (
            // Sessions are not built yet (SSH-17): the tab says so, and which server it is for.
            <div id={`tab-panel-${active.id}`} role="tabpanel" aria-labelledby={`tab-${active.id}`} className="tab-panel">
              <EmptyState
                icon="session"
                title={active.name}
                text={t("tabs.notConnectedText", { host: active.host })}
              />
              <p className="tab-state">{t("tabs.notConnected")}</p>
            </div>
          ) : (
            <EmptyState icon="session" title={t("sessions.emptyTitle")} text={t("sessions.emptyText")} />
          )}
        </div>
      </main>
    </div>
  );
}
