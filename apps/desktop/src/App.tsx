import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, events, type SessionStateItem, type SettingsState_Serialize } from "./bindings";
import { ActivityBar } from "./components/ActivityBar";
import { Dialog } from "./components/Dialog";
import { EmptyState } from "./components/EmptyState";
import { Icon } from "./components/Icons";
import { Prompts } from "./components/PromptDialog";
import { SettingsDialog } from "./components/SettingsDialog";
import { Sidebar } from "./components/Sidebar";
import { TabStrip } from "./components/TabStrip";
import { TerminalView } from "./components/TerminalView";
import {
  type Connection,
  closed,
  NO_TABS,
  opened,
  sessionOf,
  type Tab,
  type Tabs,
  withSession,
} from "./connections";
import { errorText } from "./errorText";
import { applyLanguage } from "./i18n";
import { isTrouble, refusedKey, stateText } from "./sessionState";
import type { Settings, SettingsCategory } from "./settings";
import { matches, SHORTCUTS } from "./shortcuts";
import { CONNECTIONS, HIDDEN, type SidePanel, toggled } from "./sidePanel";
import { chooseTheme } from "./theme";

/** The size a session opens at, before its terminal has fitted its pane and said its own. */
const OPENING_SIZE = { cols: 120, rows: 32 };

/** The window: the activity bar, the side panel, and the tab strip over the sessions. The
 *  settings it applies are what the configuration last saved, from any window (SSH-48); the
 *  sessions' states are the core's, as it announces them (SSH-20). */
export default function App({ initial }: { initial: SettingsState_Serialize | null }) {
  const { t } = useTranslation("shell");
  const [panel, setPanel] = useState<SidePanel>(CONNECTIONS);
  const [tabs, setTabs] = useState<Tabs>(NO_TABS);
  const [settings, setSettings] = useState<Settings | null>(initial?.settings ?? null);
  const [settingsProblem, setSettingsProblem] = useState<string | null>(initial?.problem ?? null);
  const [states, setStates] = useState<ReadonlyMap<number, SessionStateItem>>(new Map());
  const nextTab = useRef(1);
  const newTabId = () => nextTab.current++;
  /** The Settings dialog, open on a category, or closed (`null`). */
  const [settingsOpen, setSettingsOpen] = useState<SettingsCategory | null>(null);
  /** The category it opens on next: the one last shown. */
  const lastCategory = useRef<SettingsCategory>("appearance");
  const settingsOpenRef = useRef(settingsOpen);
  settingsOpenRef.current = settingsOpen;
  const openSettings = (category: SettingsCategory = lastCategory.current) => {
    lastCategory.current = category;
    setSettingsOpen(category);
  };

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // While Settings is open, the app's shortcuts do not act behind it.
      if (event.defaultPrevented || settingsOpenRef.current !== null) return;
      if (matches(event, SHORTCUTS.toggleSidePanel)) {
        event.preventDefault();
        setPanel(toggled);
      } else if (matches(event, SHORTCUTS.openSettings)) {
        event.preventDefault();
        openSettings();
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
      applyLanguage(event.payload.settings.language);
    });
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  // The core's sessions: the list once, then every change it announces.
  useEffect(() => {
    const listening = events.sessionEvent.listen(({ payload }) => {
      setStates((current) => {
        const next = new Map(current);
        switch (payload.event) {
          case "opened":
            next.set(payload.session.session, payload.session.state);
            break;
          case "changed":
            next.set(payload.session, payload.state);
            break;
          case "removed":
            next.delete(payload.session);
            break;
          case "groupChanged":
            break;
          default: {
            const unknown: never = payload;
            return unknown;
          }
        }
        return next;
      });
    });
    void commands.listSessions().then((result) => {
      if (result.status === "ok") {
        setStates((current) => {
          const next = new Map(current);
          for (const session of result.data) if (!next.has(session.session)) next.set(session.session, session.state);
          return next;
        });
      }
    });
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  const openConnection = (connection: Connection) => {
    const id = newTabId();
    setTabs((current) => opened(current, connection, id));
    void commands.openSession(connection.key, OPENING_SIZE).then((result) => {
      setTabs((current) =>
        withSession(
          current,
          id,
          result.status === "ok"
            ? { kind: "open", session: result.data }
            : { kind: "refused", message: errorText(t, "open", result.error) },
        ),
      );
    });
  };

  // Closing a tab ends its session (asking first when it is live arrives with SSH-23).
  const closeTab = (id: number) => {
    const tab = tabs.tabs.find((candidate) => candidate.id === id);
    const session = tab ? sessionOf(tab) : null;
    if (session !== null) void commands.closeSession(session);
    setTabs((current) => closed(current, id));
  };

  const active = tabs.tabs.find((tab) => tab.id === tabs.active);
  return (
    <div className="app" data-side-panel={panel.kind} data-sidebar-side={settings?.sidebar ?? "left"}>
      <ActivityBar
        panel={panel}
        settingsOpen={settingsOpen !== null}
        onToggle={() => setPanel(toggled)}
        onSettings={() => openSettings()}
      />
      {panel.kind === "connections" && (
        <Sidebar
          onHide={() => setPanel(HIDDEN)}
          onOpen={openConnection}
          activeKey={active ? active.key : null}
          followActiveTab={settings?.followActiveTab ?? false}
        />
      )}
      <main className="main" aria-label={t("sessions.label")}>
        <TabStrip
          tabs={tabs}
          states={states}
          onActivate={(id) => setTabs((current) => ({ ...current, active: id }))}
          onClose={closeTab}
        />
        <div className="workspace">
          {tabs.tabs.map((tab) => (
            <div
              key={tab.id}
              id={`tab-panel-${tab.id}`}
              role="tabpanel"
              aria-labelledby={`tab-${tab.id}`}
              className="tab-panel"
              hidden={tab.id !== tabs.active}
            >
              <TabContent tab={tab} visible={tab.id === tabs.active} states={states} settings={settings} />
            </div>
          ))}
          {!active && <EmptyState icon="session" title={t("sessions.emptyTitle")} text={t("sessions.emptyText")} />}
        </div>
      </main>
      <Prompts />
      {settingsOpen !== null &&
        (settings ? (
          <SettingsDialog
            settings={settings}
            problem={settingsProblem}
            category={settingsOpen}
            onCategory={openSettings}
            onClose={() => setSettingsOpen(null)}
          />
        ) : (
          <SettingsUnavailable onClose={() => setSettingsOpen(null)} />
        ))}
    </div>
  );
}

/** Settings when there is no personal folder to read them from. */
function SettingsUnavailable({ onClose }: { onClose: () => void }) {
  const { t } = useTranslation("shell");
  return (
    <Dialog title={t("settings.title")} size="sm" onCancel={onClose}>
      <p className="dialog-text">{t("settings.unavailable")}</p>
      <div className="dialog-actions">
        <button type="button" className="button button-primary" data-autofocus onClick={onClose}>
          {t("settings.close")}
        </button>
      </div>
    </Dialog>
  );
}

function TabContent({
  tab,
  visible,
  states,
  settings,
}: {
  tab: Tab;
  visible: boolean;
  states: ReadonlyMap<number, SessionStateItem>;
  settings: Settings | null;
}) {
  const { t } = useTranslation("shell");
  const session = tab.session;
  switch (session.kind) {
    case "opening":
      return <p className="session-status">{t("session.opening")}</p>;
    case "refused":
      return (
        <p className="session-status session-trouble" role="alert">
          <Icon name="error" />
          <span>{session.message}</span>
        </p>
      );
    case "open": {
      const state = states.get(session.session);
      const text = state ? stateText(state) : null;
      const refused = state ? refusedKey(state) : null;
      return (
        <>
          {refused && (
            <section className="key-refused" role="alert" aria-labelledby={`key-refused-${tab.id}`}>
              <h2 id={`key-refused-${tab.id}`} className="key-refused-title">
                <Icon name="keyRefused" />
                <span>{t(refused.title.key, { ...refused.title.values })}</span>
              </h2>
              <p className="key-refused-text">{t(refused.body.key, { ...refused.body.values })}</p>
              <p className="key-refused-where">{t(refused.where.key, { ...refused.where.values })}</p>
              <p className="key-refused-text">{t(refused.todo.key, { ...refused.todo.values })}</p>
            </section>
          )}
          {/* A refused key never connected: there is no terminal to show under it. */}
          {settings && !refused && (
            <TerminalView session={session.session} visible={visible} settings={settings} label={tab.name} />
          )}
          {state && text && (
            <p className={isTrouble(state) ? "session-status session-trouble" : "session-status"} role="status">
              {isTrouble(state) && <Icon name="error" />}
              <span>{t(text.key, { ...text.values })}</span>
            </p>
          )}
        </>
      );
    }
    default: {
      const unknown: never = session;
      return unknown;
    }
  }
}
