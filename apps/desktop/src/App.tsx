import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { events, type SettingsState_Serialize } from "./bindings";
import { ActivityBar } from "./components/ActivityBar";
import { EmptyState } from "./components/EmptyState";
import { SettingsPage } from "./components/SettingsPage";
import { Sidebar } from "./components/Sidebar";
import { TabStrip } from "./components/TabStrip";
import { closed, NO_TABS, opened, openedSettings, type Tab, type Tabs } from "./connections";
import type { Settings } from "./settings";
import { matches, SHORTCUTS } from "./shortcuts";
import { CONNECTIONS, HIDDEN, type SidePanel, toggled } from "./sidePanel";
import { chooseTheme } from "./theme";

/** The window: the activity bar, the side panel, and the tab strip over the sessions. The
 *  settings it applies are what the configuration last saved, from any window (SSH-48). */
export default function App({ initial }: { initial: SettingsState_Serialize | null }) {
  const { t } = useTranslation("shell");
  const [panel, setPanel] = useState<SidePanel>(CONNECTIONS);
  const [tabs, setTabs] = useState<Tabs>(NO_TABS);
  const [settings, setSettings] = useState<Settings | null>(initial?.settings ?? null);
  const [settingsProblem, setSettingsProblem] = useState<string | null>(initial?.problem ?? null);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      if (matches(event, SHORTCUTS.toggleSidePanel)) {
        event.preventDefault();
        setPanel(toggled);
      } else if (matches(event, SHORTCUTS.openSettings)) {
        event.preventDefault();
        setTabs(openedSettings);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Every window hears what any of them saved, and applies it.
  useEffect(() => {
    const listening = events.settingsChanged.listen((event) => {
      setSettings(event.payload.settings);
      setSettingsProblem(null);
      chooseTheme(event.payload.settings.theme);
    });
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const active = tabs.tabs.find((tab) => tab.id === tabs.active);
  return (
    <div className="app" data-side-panel={panel.kind} data-sidebar-side={settings?.sidebar ?? "left"}>
      <ActivityBar
        panel={panel}
        settingsOpen={active?.kind === "settings"}
        onToggle={() => setPanel(toggled)}
        onSettings={() => setTabs(openedSettings)}
      />
      {panel.kind === "connections" && (
        <Sidebar
          onHide={() => setPanel(HIDDEN)}
          onOpen={(connection) => setTabs((current) => opened(current, connection))}
          activeKey={active?.kind === "connection" ? active.key : null}
          followActiveTab={settings?.followActiveTab ?? false}
        />
      )}
      <main className="main" aria-label={t("sessions.label")}>
        <TabStrip
          tabs={tabs}
          onActivate={(id) => setTabs((current) => ({ ...current, active: id }))}
          onClose={(id) => setTabs((current) => closed(current, id))}
        />
        <div className="workspace">
          {active ? (
            <div id={`tab-panel-${active.id}`} role="tabpanel" aria-labelledby={`tab-${active.id}`} className="tab-panel">
              <TabContent tab={active} settings={settings} settingsProblem={settingsProblem} />
            </div>
          ) : (
            <EmptyState icon="session" title={t("sessions.emptyTitle")} text={t("sessions.emptyText")} />
          )}
        </div>
      </main>
    </div>
  );
}

function TabContent({
  tab,
  settings,
  settingsProblem,
}: {
  tab: Tab;
  settings: Settings | null;
  settingsProblem: string | null;
}) {
  const { t } = useTranslation("shell");
  switch (tab.kind) {
    case "connection":
      // Sessions are not built yet (SSH-17): the tab says so, and which server it is for.
      return (
        <>
          <EmptyState icon="session" title={tab.name} text={t("tabs.notConnectedText", { host: tab.host })} />
          <p className="tab-state">{t("tabs.notConnected")}</p>
        </>
      );
    case "settings":
      return settings ? (
        <SettingsPage settings={settings} problem={settingsProblem} />
      ) : (
        <EmptyState icon="settings" title={t("settings.title")} text={t("settings.unavailable")} />
      );
    default: {
      const unknown: never = tab;
      return unknown;
    }
  }
}
