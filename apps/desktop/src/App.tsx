import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, events, type MissingValuesItem, type SchemeItem, type SessionStateItem, type SettingsState_Serialize } from "./bindings";
import { ActivityBar } from "./components/ActivityBar";
import { ConnectionDialog } from "./components/ConnectionDialog";
import { Dialog } from "./components/Dialog";
import { EmptyState } from "./components/EmptyState";
import { FileExplorer } from "./components/FileExplorer";
import { Icon } from "./components/Icons";
import { MissingValues } from "./components/MissingValues";
import { Panes } from "./components/Panes";
import { LogPanel } from "./components/LogPanel";
import { Prompts } from "./components/PromptDialog";
import { SettingsDialog } from "./components/SettingsDialog";
import { Sidebar } from "./components/Sidebar";
import { TabStrip } from "./components/TabStrip";
import { TerminalView } from "./components/TerminalView";
import { TransfersPanel, useTransfers } from "./components/TransfersPanel";
import { ForwardsPanel, useForwards } from "./components/ForwardsPanel";
import { runningCount } from "./forwards";
import {
  type Connection,
  closed,
  displayName,
  NO_TABS,
  opened,
  openedFiles,
  sessionOf,
  type Tab,
  type Tabs,
  withSession,
  withFilesPanel,
  openedQuick,
  type QuickItem,
  quickForm,
  savedQuick,
  type Section,
  focusedPane,
  splitTab,
  stripTabs,
  withGroup,
} from "./connections";
import { errorText } from "./errorText";
import { savePlaces } from "./teams";
import { chooseScheme, type SchemeChoice, SYSTEM_SCHEME, terminalColors } from "./schemes";
import { applyLanguage } from "./i18n";
import { isTrouble, refusedKey, stateText } from "./sessionState";
import {
  asksBeforeClosing,
  cycled,
  duplicated,
  endedCleanly,
  moved,
  renamed,
  tabLabel,
  tabOfSession,
  windowTitle,
  withRemoteTitle,
} from "./tabs";
import type { Settings, SettingsCategory } from "./settings";
import { matches, PANE_KEYS, paneKey, SHORTCUTS } from "./shortcuts";
import { type Direction, focusedOf, neighbour, panesOf, resized, swapped, tiled, withSizes } from "./panes";
import { CONNECTIONS, HIDDEN, pressed, type SidePanel, toggled } from "./sidePanel";
import { activeCount } from "./transfers";
import { chooseTheme } from "./theme";
import { asksValues } from "./values";

/** The size a session opens at, before its terminal has fitted its pane and said its own. */
const OPENING_SIZE = { cols: 120, rows: 32 };

/** The window: the activity bar, the side panel, and the tab strip over the sessions. The
 *  settings it applies are what the configuration last saved, from any window (SSH-48); the
 *  sessions' states are the core's, as it announces them (SSH-20). */
export default function App({ initial }: { initial: SettingsState_Serialize | null }) {
  const { t } = useTranslation("shell");
  const [panel, setPanel] = useState<SidePanel>(CONNECTIONS);
  const transfers = useTransfers();
  const forwards = useForwards();
  const [tabs, setTabs] = useState<Tabs>(NO_TABS);
  const [settings, setSettings] = useState<Settings | null>(initial?.settings ?? null);
  const [settingsProblem, setSettingsProblem] = useState<string | null>(initial?.problem ?? null);
  const [states, setStates] = useState<ReadonlyMap<number, SessionStateItem>>(new Map());
  // The legacy algorithms each session is connected with, as the core named them (ADR-019).
  const [legacy, setLegacy] = useState<ReadonlyMap<number, readonly string[]>>(new Map());
  // The color schemes (SSH-49), and the one each tab's connection names in its files (`null`:
  // the person's default). A scheme edited in Settings is here as it is edited.
  const [schemes, setSchemes] = useState<readonly SchemeItem[]>([]);
  const [tabSchemes, setTabSchemes] = useState<ReadonlyMap<number, string | null>>(new Map());
  const reloadSchemes = () => {
    void commands.colorSchemes().then((result) => {
      if (result.status === "ok") setSchemes(result.data.schemes);
    });
  };
  // A password the person asked to remember that the keychain did not keep, per session, until
  // the person dismisses it (SSH-155): the session goes on, and the person must know.
  const [notSaved, setNotSaved] = useState<ReadonlyMap<number, string>>(new Map());
  const dismissNotSaved = (session: number) =>
    setNotSaved((current) => {
      const next = new Map(current);
      next.delete(session);
      return next;
    });
  // Each session's connection log as this window heard it (SSH-156), and whose panel is open.
  const [logs, setLogs] = useState<ReadonlyMap<number, readonly string[]>>(new Map());
  const [logsOpen, setLogsOpen] = useState<ReadonlySet<number>>(new Set());
  const toggleLog = (session: number) =>
    setLogsOpen((current) => {
      const next = new Set(current);
      if (next.has(session)) next.delete(session);
      else next.add(session);
      return next;
    });
  const setLogOf = (session: number, lines: readonly string[]) => setLogs((current) => new Map(current).set(session, lines));
  const nextTab = useRef(1);
  const newTabId = () => nextTab.current++;
  /** The Settings dialog, open on a category, or closed (`null`). */
  const [settingsOpen, setSettingsOpen] = useState<SettingsCategory | null>(null);
  /** The category it opens on next: the one last shown. */
  const lastCategory = useRef<SettingsCategory>("appearance");
  const settingsOpenRef = useRef(settingsOpen);
  settingsOpenRef.current = settingsOpen;
  /** What the known hosts page searches for when Settings opens on it. */
  const [knownHostsQuery, setKnownHostsQuery] = useState("");
  const openSettings = (category: SettingsCategory = lastCategory.current) => {
    lastCategory.current = category;
    if (category !== "knownHosts") setKnownHostsQuery("");
    setSettingsOpen(category);
  };
  /** The changed-key error opens the known hosts page at its host: it never accepts the key. */
  const openKnownHosts = (host: string) => {
    setKnownHostsQuery(host);
    lastCategory.current = "knownHosts";
    setSettingsOpen("knownHosts");
  };
  /** Tabs waiting for the person to confirm closing their live sessions. */
  const [confirmClose, setConfirmClose] = useState<{ readonly ids: readonly number[]; readonly live: number; readonly name: string } | null>(null);
  /** The tab being renamed. */
  const [renaming, setRenaming] = useState<number | null>(null);
  // A connection that needs values the person has not given, asked before it opens (SSH-85).
  const [asking, setAsking] = useState<{
    readonly connection: Connection;
    readonly missing: MissingValuesItem;
    /** What opens once they are given: a session, or the server's files alone. */
    readonly then: "session" | "files";
  } | null>(null);
  // What the listeners below read without being made again.
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const statesRef = useRef(states);
  statesRef.current = states;
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // While Settings is open, the app's shortcuts do not act behind it.
      if (event.defaultPrevented || settingsOpenRef.current !== null) return;
      // A focused terminal keeps every key it can send (docs/ui-guidelines.md).
      const inTerminal = event.target instanceof Element && event.target.closest(".xterm") !== null;
      if (matches(event, SHORTCUTS.toggleSidePanel) && !inTerminal) {
        event.preventDefault();
        setPanel(toggled);
      } else if (matches(event, SHORTCUTS.openSettings)) {
        event.preventDefault();
        openSettings();
      } else if (matches(event, SHORTCUTS.closeTab) && !inTerminal) {
        const active = tabsRef.current.active;
        if (active !== null) {
          event.preventDefault();
          requestClose([active]);
        }
      } else if ((matches(event, SHORTCUTS.nextTab) || matches(event, SHORTCUTS.previousTab)) && !inTerminal) {
        event.preventDefault();
        setTabs((current) => cycled(current, matches(event, SHORTCUTS.nextTab) ? 1 : -1));
      } else {
        // The panes' keys act in a focused terminal too: it lets them through (SSH-40).
        const action = paneKey(event);
        if (action !== null && tabsRef.current.active !== null) {
          event.preventDefault();
          paneAction(action);
        }
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(reloadSchemes, []);

  // Which scheme each tab's connection names: asked once per tab, and again whenever the files
  // change (an edit, a pull).
  const schemeKeys = tabs.tabs.map((tab) => `${tab.id} ${tab.key.folder ?? ""} ${tab.key.id}`).join("\n");
  const [filesChanged, setFilesChanged] = useState(0);
  useEffect(() => {
    const listening = events.connectionsChanged.listen(() => setFilesChanged((n) => n + 1));
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);
  useEffect(() => {
    for (const tab of tabsRef.current.tabs) {
      void commands.connectionScheme(tab.key).then((result) => {
        const scheme = result.status === "ok" ? result.data : null;
        setTabSchemes((current) => (current.get(tab.id) === scheme && current.has(tab.id) ? current : new Map(current).set(tab.id, scheme)));
      });
    }
  }, [schemeKeys, filesChanged]);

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
      if (payload.event === "legacyAlgorithms") {
        setLegacy((current) => new Map(current).set(payload.session, payload.algorithms));
        return;
      }
      if (payload.event === "secretNotSaved") {
        setNotSaved((current) => new Map(current).set(payload.session, payload.message));
        return;
      }
      if (payload.event === "logLine") {
        setLogs((current) => new Map(current).set(payload.session, [...(current.get(payload.session) ?? []), payload.line]));
        return;
      }
      if (payload.event === "removed") {
        dismissNotSaved(payload.session);
        setLogs((current) => {
          const next = new Map(current);
          next.delete(payload.session);
          return next;
        });
        setLegacy((current) => {
          if (!current.has(payload.session)) return current;
          const next = new Map(current);
          next.delete(payload.session);
          return next;
        });
      }
      setStates((current) => {
        const next = new Map(current);
        switch (payload.event) {
          case "opened":
            next.set(payload.session.session, payload.session.state);
            break;
          case "changed":
            next.set(payload.session, payload.state);
            // An option, off by default: a session that ends on its own with a clean exit
            // closes its tab. After a failure or a lost connection the tab always stays.
            if (endedCleanly(payload.state) && settingsRef.current?.closeOnCleanExit) {
              const session = payload.session;
              void commands.closeSession(session);
              setTabs((tabs) => {
                const tab = tabOfSession(tabs, session);
                return tab ? closed(tabs, tab.id) : tabs;
              });
            }
            break;
          case "removed":
            next.delete(payload.session);
            break;
          case "onConnection":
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
        setLegacy((current) => {
          const next = new Map(current);
          for (const session of result.data) {
            if (session.legacyAlgorithms.length > 0 && !next.has(session.session)) {
              next.set(session.session, session.legacyAlgorithms);
            }
          }
          return next;
        });
      }
    });
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);

  /** Opens a connection in a new tab; first, every value it needs that the person has not
   *  given is asked, together, once (TEAM-8). One the core refuses to look at (an untrusted or
   *  changed team folder) opens, and its tab says why. */
  const openConnection = (connection: Connection) => askValuesThen(connection, "session");
  /** Opens a server's files on their own (SSH-53): a tab with no terminal, its explorer on a
   *  connection of its own; its values asked first, as a session's are. */
  const openFiles = (connection: Connection) => askValuesThen(connection, "files");
  const askValuesThen = (connection: Connection, then: "session" | "files") => {
    void commands.missingValues(connection.key).then((result) => {
      if (result.status === "ok" && asksValues(result.data)) setAsking({ connection, missing: result.data, then });
      else openThen(connection, then);
    });
  };
  const openThen = (connection: Connection, then: "session" | "files") => {
    switch (then) {
      case "session":
        openTab(connection);
        return;
      case "files": {
        const id = newTabId();
        setTabs((current) => openedFiles(current, connection, id));
        return;
      }
      default: {
        const unknown: never = then;
        return unknown;
      }
    }
  };

  const openTab = (connection: Connection) => {
    const id = newTabId();
    setTabs((current) => opened(current, connection, id));
    startSession(id, connection.key);
  };

  /** Opens a quick connection (CONN-5) in a new tab: `null`, or why what was typed is not one
   *  (said under the field, where it was typed). */
  const openQuick = async (text: string, legacy: boolean): Promise<string | null> => {
    const result = await commands.openQuickSession(text, legacy, OPENING_SIZE);
    if (result.status === "error") return errorText(t, "open", result.error);
    const id = newTabId();
    setTabs((current) => openedQuick(current, result.data.target, result.data.session, id));
    return null;
  };

  /** The tab whose quick connection is being saved, in the connection editor. */
  const [savingQuick, setSavingQuick] = useState<{ readonly tab: number; readonly target: QuickItem } | null>(null);
  /** The connection the tree shows next, after one was saved here: it reloads and selects it. */
  const [treeReload, setTreeReload] = useState<{ readonly key: Connection["key"]; readonly n: number } | null>(null);
  const showInTree = (key: Connection["key"]) => setTreeReload((current) => ({ key, n: (current?.n ?? 0) + 1 }));

  /** Opens the session of tab `id`, and gives the tab its session or the refusal. */
  const startSession = (id: number, key: Connection["key"]) => {
    void commands.openSession(key, OPENING_SIZE).then((result) => {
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

  const duplicateTab = (id: number) => {
    const focused = focusedOf(tabsRef.current.groups, id);
    const tab = tabsRef.current.tabs.find((candidate) => candidate.id === focused);
    if (!tab) return;
    if (tab.quick) {
      // A quick connection is opened again from what was typed.
      void openQuick(tab.quick.text, tab.quick.legacyAlgorithms);
      return;
    }
    const copy = newTabId();
    setTabs((current) => duplicated(current, tab, copy));
    // A tab of files alone is copied as one: its explorer opens its own channel.
    if (tab.session.kind !== "noTerminal") startSession(copy, tab.key);
  };

  /** Splits the focused pane of the tab in front: a new session of the same connection beside
   *  it (`row`) or below it (`column`), which takes the focus (SSH-40). */
  const splitPane = (leader: number, direction: Direction) => {
    const current = tabsRef.current;
    const focused = focusedOf(current.groups, leader);
    const of = current.tabs.find((candidate) => candidate.id === focused);
    if (!of) return;
    const id = newTabId();
    const pane: Tab = { ...of, id, session: { kind: "opening" }, customName: null, remoteTitle: null };
    setTabs((now) => splitTab(now, focused, direction, pane));
    if (of.quick) {
      // A quick connection's pane is opened again from what was typed: no file holds it.
      void commands.openQuickSession(of.quick.text, of.quick.legacyAlgorithms, OPENING_SIZE).then((result) => {
        setTabs((now) =>
          withSession(
            now,
            id,
            result.status === "ok"
              ? { kind: "open", session: result.data.session }
              : { kind: "refused", message: errorText(t, "open", result.error) },
          ),
        );
      });
    } else {
      startSession(id, of.key);
    }
  };

  /** What a pane key does to the tab in front. */
  const paneAction = (action: (typeof PANE_KEYS)[number]["action"]) => {
    const current = tabsRef.current;
    const leader = current.active;
    if (leader === null) return;
    const focused = focusedOf(current.groups, leader);
    const layout = current.groups.get(leader)?.layout;
    switch (action.kind) {
      case "split":
        splitPane(leader, action.direction);
        return;
      case "close":
        requestClose([focused], false);
        return;
      case "zoom":
        setTabs((now) => withGroup(now, leader, (group) => ({ ...group, zoomed: !group.zoomed })));
        return;
      case "focus": {
        const next = layout ? neighbour(layout, focused, action.side) : null;
        if (next !== null) setTabs((now) => focusedPane(now, next));
        return;
      }
      case "resize":
        setTabs((now) => withGroup(now, leader, (group) => ({ ...group, layout: resized(group.layout, focused, action.side) })));
        return;
      case "swap": {
        const other = layout ? neighbour(layout, focused, action.side) : null;
        if (other !== null) {
          setTabs((now) => withGroup(now, leader, (group) => ({ ...group, layout: swapped(group.layout, focused, other) })));
        }
        return;
      }
      default: {
        const unknown: never = action;
        return unknown;
      }
    }
  };

  /** Lays the tab's panes out as an even grid, as WinSSHTerm's tiling does. */
  const tilePanes = (leader: number) =>
    setTabs((now) => withGroup(now, leader, (group) => ({ ...group, layout: tiled(panesOf(now.groups, leader)), zoomed: false })));

  /** Connects a tab's disconnected or failed session again, in the same tab (TERM-6): its
   *  questions are asked in this window, and nothing typed before is sent again. */
  const reconnectTab = (id: number) => {
    const focused = focusedOf(tabsRef.current.groups, id);
    const tab = tabsRef.current.tabs.find((candidate) => candidate.id === focused);
    const session = tab ? sessionOf(tab) : null;
    if (session !== null) void commands.reconnectSession(session);
  };

  /** Closing tabs ends their sessions, asking first as the settings say (WORK-1). */
  const requestClose = (ids: readonly number[], whole = true) => {
    // A strip's tab is every pane of it; a pane alone when `whole` is false (SSH-40).
    const panes = whole ? ids.flatMap((id) => panesOf(tabsRef.current.groups, id)) : ids;
    const closing = tabsRef.current.tabs.filter((tab) => panes.includes(tab.id));
    if (closing.length === 0) return;
    const question = settingsRef.current?.closeQuestion ?? "liveSession";
    const { ask, live } = asksBeforeClosing(question, closing, statesRef.current);
    const first = closing[0];
    if (ask && first) {
      setConfirmClose({ ids: closing.map((tab) => tab.id), live, name: tabLabel(first, settingsRef.current?.remoteTitle ?? false) });
    } else {
      closeNow(closing.map((tab) => tab.id));
    }
  };
  const closeNow = (ids: readonly number[]) => {
    for (const tab of tabsRef.current.tabs) {
      if (!ids.includes(tab.id)) continue;
      const session = sessionOf(tab);
      if (session !== null) void commands.closeSession(session);
    }
    setTabs((current) => ids.reduce((acc, id) => closed(acc, id), current));
  };

  const strip = stripTabs(tabs);
  const active = strip.find((tab) => tab.id === tabs.active);
  const remoteTitles = settings?.remoteTitle ?? false;

  // The window's title follows the tab in front, by the settings' pattern (SSH-23).
  const title = windowTitle(settings?.windowTitle ?? "{name}", active, t("appName"));
  useEffect(() => {
    void commands.setWindowTitle(title);
  }, [title]);
  return (
    <div className="app" data-side-panel={panel.kind} data-sidebar-side={settings?.sidebar ?? "left"}>
      <ActivityBar
        panel={panel}
        settingsOpen={settingsOpen !== null}
        activeTransfers={activeCount(transfers)}
        runningForwards={runningCount(forwards)}
        onPress={(view) => setPanel((current) => pressed(current, view))}
        onSettings={() => openSettings()}
      />
      {panel.kind === "connections" && (
        <Sidebar
          onHide={() => setPanel(HIDDEN)}
          onOpen={openConnection}
          onOpenFiles={openFiles}
          activeKey={active ? active.key : null}
          followActiveTab={settings?.followActiveTab ?? false}
          onQuick={openQuick}
          reloadTo={treeReload}
        />
      )}
      {panel.kind === "transfers" && <TransfersPanel transfers={transfers} onHide={() => setPanel(HIDDEN)} />}
      {panel.kind === "forwards" && <ForwardsPanel forwards={forwards} onHide={() => setPanel(HIDDEN)} />}
      <main className="main" aria-label={t("sessions.label")}>
        <TabStrip
          tabs={{ ...tabs, tabs: strip }}
          states={states}
          remoteTitles={remoteTitles}
          onActivate={(id) => setTabs((current) => ({ ...current, active: id }))}
          onClose={(id) => requestClose([id])}
          onCloseOthers={(id) => requestClose(tabsRef.current.tabs.filter((tab) => tab.id !== id).map((tab) => tab.id))}
          onRename={setRenaming}
          onDuplicate={duplicateTab}
          onReconnect={reconnectTab}
          onLog={(id) => {
            const tab = tabsRef.current.tabs.find((candidate) => candidate.id === id);
            const session = tab ? sessionOf(tab) : null;
            if (session !== null) toggleLog(session);
          }}
          onSplit={splitPane}
          onTile={tilePanes}
          splitTabs={new Set(tabs.groups.keys())}
          onToggleFiles={(id) => setTabs((current) => withFilesPanel(current, id, !current.tabs.find((tab) => tab.id === id)?.filesPanel))}
          onMove={(id, to) => setTabs((current) => moved(current, id, to))}
        />
        <div className="workspace">
          {strip.map(({ id }) => {
            const group = tabs.groups.get(id);
            const focused = group?.focused ?? id;
            const content = (paneId: number, shown: boolean) => {
              const pane = tabs.tabs.find((candidate) => candidate.id === paneId);
              return pane ? (
                // The pane the pointer goes down in takes the focus.
                <div className="pane-body" onPointerDownCapture={() => paneId !== focused && setTabs((now) => focusedPane(now, paneId))}>
                  <TabContent
                    tab={pane}
                    visible={id === tabs.active && shown}
                    focused={paneId === focused}
                    states={states}
                    legacy={legacy}
                    notSaved={notSaved}
                    onDismissNotSaved={dismissNotSaved}
                    logs={logs}
                    logsOpen={logsOpen}
                    onToggleLog={toggleLog}
                    onLog={setLogOf}
                    settings={settings}
                    scheme={chooseScheme(schemes, tabSchemes.get(pane.id) ?? null, settings?.scheme ?? SYSTEM_SCHEME)}
                    onTitle={(session, text) => setTabs((current) => withRemoteTitle(current, session, text))}
                    onSaveQuick={(target) => setSavingQuick({ tab: paneId, target })}
                    onKnownHosts={openKnownHosts}
                  />
                </div>
              ) : null;
            };
            return (
              <div
                key={id}
                id={`tab-panel-${id}`}
                role="tabpanel"
                aria-labelledby={`tab-${id}`}
                className="tab-panel"
                hidden={id !== tabs.active}
              >
                {group ? (
                  <Panes
                    layout={group.layout}
                    zoomed={group.zoomed}
                    focused={focused}
                    pane={content}
                    onSizes={(path, sizes) =>
                      setTabs((now) => withGroup(now, id, (g) => ({ ...g, layout: withSizes(g.layout, path, sizes) })))
                    }
                  />
                ) : (
                  content(id, true)
                )}
              </div>
            );
          })}
          {!active && <EmptyState icon="session" title={t("sessions.emptyTitle")} text={t("sessions.emptyText")} />}
        </div>
      </main>
      <Prompts />
      {asking && (
        <MissingValues
          connectionKey={asking.connection.key}
          name={displayName(asking.connection)}
          missing={asking.missing}
          onCancel={() => setAsking(null)}
          onSaved={() => {
            const { connection, then } = asking;
            setAsking(null);
            openThen(connection, then);
          }}
        />
      )}
      {savingQuick && (
        <ConnectionDialog
          // A quick connection is saved among the personal ones; moving it to a team folder is
          // the tree's.
          mode={{ kind: "add", places: savePlaces([]) }}
          initial={quickForm(savingQuick.target)}
          said={SAVE_QUICK_SECTIONS}
          onCancel={() => setSavingQuick(null)}
          onChanged={showInTree}
          onSaved={(key) => {
            const saving = savingQuick;
            setSavingQuick(null);
            const name = quickForm(saving.target).name;
            setTabs((current) => savedQuick(current, saving.tab, key, name));
            showInTree(key);
          }}
        />
      )}
      {settingsOpen !== null &&
        (settings ? (
          <SettingsDialog
            settings={settings}
            problem={settingsProblem}
            category={settingsOpen}
            onCategory={openSettings}
            onClose={() => setSettingsOpen(null)}
            knownHostsQuery={knownHostsQuery}
            schemes={schemes}
            onSchemeDraft={(id, colors) =>
              setSchemes((current) => current.map((scheme) => (scheme.id === id ? { ...scheme, colors } : scheme)))
            }
            onSchemesChanged={reloadSchemes}
          />
        ) : (
          <SettingsUnavailable onClose={() => setSettingsOpen(null)} />
        ))}
      {confirmClose && (
        <CloseSessions
          live={confirmClose.live}
          name={confirmClose.name}
          onCancel={() => setConfirmClose(null)}
          onClose={() => {
            closeNow(confirmClose.ids);
            setConfirmClose(null);
          }}
        />
      )}
      {renaming !== null && (
        <RenameTab
          initial={tabs.tabs.find((tab) => tab.id === renaming)?.customName ?? ""}
          placeholder={tabs.tabs.find((tab) => tab.id === renaming)?.name ?? ""}
          onCancel={() => setRenaming(null)}
          onRename={(name) => {
            setTabs((current) => renamed(current, renaming, name));
            setRenaming(null);
          }}
        />
      )}
    </div>
  );
}

/** "Close the session?" before closing live sessions: Cancel has the focus. */
function CloseSessions({ live, name, onCancel, onClose }: { live: number; name: string; onCancel: () => void; onClose: () => void }) {
  const { t } = useTranslation("shell");
  const many = live > 1;
  return (
    <Dialog
      title={many ? t("closeSessions.titleMany", { count: String(live) }) : t("closeSessions.titleOne")}
      size="sm"
      onCancel={onCancel}
    >
      <p className="dialog-text">
        {many ? t("closeSessions.bodyMany", { count: String(live) }) : t("closeSessions.bodyOne", { name })}
      </p>
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-danger" onClick={onClose}>
          {many ? t("closeSessions.confirmMany") : t("closeSessions.confirmOne")}
        </button>
      </div>
    </Dialog>
  );
}

/** Renaming a tab: the person's name for it wins over every other; empty gives it back. */
function RenameTab({
  initial,
  placeholder,
  onCancel,
  onRename,
}: {
  initial: string;
  placeholder: string;
  onCancel: () => void;
  onRename: (name: string) => void;
}) {
  const { t } = useTranslation("shell");
  const [name, setName] = useState(initial);
  return (
    <Dialog title={t("tabs.renameTitle")} size="sm" onCancel={onCancel}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          onRename(name);
        }}
      >
        <div className="field">
          <label htmlFor="rename-tab">{t("tabs.renameLabel")}</label>
          <input
            id="rename-tab"
            className="input"
            data-autofocus
            autoComplete="off"
            spellCheck={false}
            value={name}
            placeholder={placeholder}
            onChange={(event) => setName(event.target.value)}
          />
          <p className="field-help">{t("tabs.renameHelp")}</p>
        </div>
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary">
            {t("tabs.renameConfirm")}
          </button>
        </div>
      </form>
    </Dialog>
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

/** Saving a quick connection opens on what was typed, and how it logs in. */
const SAVE_QUICK_SECTIONS: ReadonlySet<Section> = new Set(["general", "authentication"]);

function TabContent({
  tab,
  visible,
  focused,
  states,
  legacy,
  notSaved,
  onDismissNotSaved,
  logs,
  logsOpen,
  onToggleLog,
  onLog,
  settings,
  scheme,
  onTitle,
  onSaveQuick,
  onKnownHosts,
}: {
  tab: Tab;
  visible: boolean;
  /** It is its tab's focused pane: its terminal takes the keys. */
  focused: boolean;
  states: ReadonlyMap<number, SessionStateItem>;
  legacy: ReadonlyMap<number, readonly string[]>;
  /** Why the keychain did not keep the password a session's person asked to remember. */
  notSaved: ReadonlyMap<number, string>;
  onDismissNotSaved: (session: number) => void;
  logs: ReadonlyMap<number, readonly string[]>;
  logsOpen: ReadonlySet<number>;
  onToggleLog: (session: number) => void;
  onLog: (session: number, lines: readonly string[]) => void;
  settings: Settings | null;
  /** Its color scheme, and the name its files gave that the person does not have. */
  scheme: SchemeChoice;
  /** The program of session `session` set its terminal's title. */
  onTitle: (session: number, title: string) => void;
  /** Saves the tab's quick connection, in the connection editor. */
  onSaveQuick: (target: QuickItem) => void;
  /** Opens the known hosts page searching for `host`. */
  onKnownHosts: (host: string) => void;
}) {
  const { t } = useTranslation("shell");
  const session = tab.session;
  switch (session.kind) {
    case "opening":
      return <p className="session-status">{t("session.opening")}</p>;
    case "noTerminal":
      return <FileExplorer connection={tab.key} name={tab.name} />;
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
      const weak = legacy.get(session.session) ?? [];
      const unsaved = notSaved.get(session.session) ?? null;
      return (
        <>
          {tab.quick && (
            <div className="session-banner session-quick" role="status">
              <span>{t("quick.notSaved", { target: tab.quick.text })}</span>
              <button type="button" className="button" onClick={() => tab.quick && onSaveQuick(tab.quick)}>
                {t("quick.save")}
              </button>
            </div>
          )}
          {scheme.missing !== null && (
            <p className="session-banner session-scheme" role="status">
              <span>{t("schemes.missing", { name: scheme.missing })}</span>
            </p>
          )}
          {/* Never silent (ADR-019): a session on a legacy algorithm names it while it lasts. */}
          {weak.length > 0 && (
            <p className="session-banner" role="status">
              <Icon name="unencrypted" />
              <span>{t("session.legacyAlgorithms", { algorithms: weak.join(", ") })}</span>
            </p>
          )}
          {unsaved !== null && (
            <div className="session-banner session-notice" role="status">
              <Icon name="error" />
              <span>{t("session.secretNotSaved", { detail: unsaved })}</span>
              <button
                type="button"
                className="icon-button"
                aria-label={t("session.dismiss")}
                title={t("session.dismiss")}
                onClick={() => onDismissNotSaved(session.session)}
              >
                <Icon name="close" />
              </button>
            </div>
          )}
          {refused && (
            <section className="key-refused" role="alert" aria-labelledby={`key-refused-${tab.id}`}>
              <h2 id={`key-refused-${tab.id}`} className="key-refused-title">
                <Icon name="keyRefused" />
                <span>{t(refused.title.key, { ...refused.title.values })}</span>
              </h2>
              <p className="key-refused-text">{t(refused.body.key, { ...refused.body.values })}</p>
              <p className="key-refused-where">{t(refused.where.key, { ...refused.where.values })}</p>
              <p className="key-refused-text">{t(refused.todo.key, { ...refused.todo.values })}</p>
              <div>
                <button type="button" className="button" onClick={() => onKnownHosts(refused.title.values.host ?? "")}>
                  {t("knownHosts.open")}
                </button>
              </div>
            </section>
          )}
          {/* A refused key never connected: there is no terminal to show under it. */}
          {settings && !refused && (
            <div className="tab-split">
              <TerminalView
                session={session.session}
                colors={scheme.scheme ? terminalColors(scheme.scheme.colors) : null}
                visible={visible}
                focused={focused}
                settings={settings}
                label={tab.name}
                guardedType={tab.guardedType}
                onTitle={(title) => onTitle(session.session, title)}
              />
              {/* Beside the terminal, on the session's connection when it can be (ADR-021). */}
              {tab.filesPanel && <FileExplorer connection={tab.key} name={tab.name} />}
            </div>
          )}
          {logsOpen.has(session.session) && (
            <LogPanel
              session={session.session}
              lines={logs.get(session.session) ?? []}
              onLines={(lines) => onLog(session.session, lines)}
              onClose={() => onToggleLog(session.session)}
            />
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
