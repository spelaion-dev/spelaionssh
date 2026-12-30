import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { useTranslation } from "react-i18next";
import type { ConnectionsMoved_Serialize, FileProblemItem, ImportSourceItem, InputGroupItem, WaitingProposalItem, WorkloadItem } from "./bindings";
import { type Agreed, type ExchangeTone, NOTHING_AGREED, exchangeIndicator } from "./keyExchange";
import type { IconName } from "./components/Icons";

/** The padlock of each thing a session can have agreed (AUTH-10). */
const PADLOCKS: Record<ExchangeTone, IconName> = {
  postQuantum: "locked",
  classical: "lockedWarning",
  legacy: "unlocked",
};
import { problemText } from "./problems";
import { openerOf } from "./tools";
import { folderHasConnected, followGroups, groupOf, joinOrder, sessionsInFolder } from "./inputGroups";
import { asksBeforeOpening, columnOf, gathered, inTurns, OPEN_AT_ONCE, openable, type OpenAs, type OpenMany, openedMany, rowOf, serversUnder, settled, spread } from "./openMany";
import { clusterHost } from "./clusters";
import type { Cluster } from "./tree";
import type { MenuItem } from "./components/Menu";
import {
  type CommandError,
  type ConnectionKeyItem_Serialize,
  commands,
  events,
  type MissingValuesItem,
  type HighlightRuleItem,
  type SchemeItem,
  type HostKeyOfferItem,
  type ServerFiguresItem,
  type SessionNoticeItem,
  type SessionStateItem,
  type SettingsState_Serialize,
  type WindowItem,
} from "./bindings";
import { ActivityBar } from "./components/ActivityBar";
import { TitleBar } from "./components/TitleBar";
import { ConnectionDialog } from "./components/ConnectionDialog";
import { Dialog } from "./components/Dialog";
import { WelcomeScreen } from "./components/WelcomeScreen";
import { FileExplorer } from "./components/FileExplorer";
import { TerminalWithFiles } from "./components/TerminalWithFiles";
import { Icon } from "./components/Icons";
import { MissingValues } from "./components/MissingValues";
import { Panes } from "./components/Panes";
import { LogPanel } from "./components/LogPanel";
import { Prompts } from "./components/PromptDialog";
import { Approvals } from "./components/Approvals";
import { ServerFigures } from "./components/ServerFigures";
import { SettingsDialog } from "./components/SettingsDialog";
import { Sidebar } from "./components/Sidebar";
import { TabStrip } from "./components/TabStrip";
import { ContainersPanel, type OpenIn } from "./components/ContainersPanel";
import { PodsPanel } from "./components/PodsPanel";
import { McpPage, type McpSection } from "./components/McpPage";
import { groupMark, hostOf, type PodsOf, type PodTab, podFilesTab, podKey, podTab, workloadOpened } from "./pods";
import { type ContainersOf, type ContainerTab, containerFilesTab, containerTab, localContainerTab } from "./containers";
import { UpdateDialog, UpdateNotice } from "./components/Updates";
import { TransfersPanel, useTransfers } from "./components/TransfersPanel";
import { ForwardsPanel, useForwards, useTools } from "./components/ForwardsPanel";
import { runningCount } from "./forwards";
import {
  type Connection,
  type ConnectionKey,
  addedTab,
  closed,
  displayName,
  keyText,
  NO_TABS,
  opened,
  openedFiles,
  sessionOf,
  type Tab,
  type Tabs,
  withSession,
  filesInside,
  hasFiles,
  withFilesPanel,
  withFilesToggled,
  openedQuick,
  panelOf,
  type QuickItem,
  quickForm,
  savedQuick,
  type Section,
  focusedPane,
  splitTab,
  stripTabs,
  withGroup,
  isLocalShellTab,
  localShellTab,
} from "./connections";
import { badgeClass, environmentName } from "./environment";
import { followChanges, onceListening } from "./follow";
import { errorText } from "./errorText";
import { savePlaces } from "./teams";
import { rulesInUse } from "./highlight";
import { chooseScheme, type SchemeChoice, SYSTEM_SCHEME, terminalColors } from "./schemes";
import { applyLanguage } from "./i18n";
import { clearedHere } from "./left";
import { clearedTone, type Notice } from "./notice";
import { connectedKeys, isTrouble, noticeText, openSessionCount, refusedKey, sayText, sessionDot, stateText } from "./sessionState";
import {
  asksBeforeClosing,
  cycled,
  duplicated,
  moved,
  paneClosedOnEnd,
  renamed,
  tabLabel,
  windowTitle,
  withRemoteTitle,
  tabOfSession,
} from "./tabs";
import { followSettings, type Settings, type SettingsCategory } from "./settings";
import { followSessions, withListed } from "./openSessions";
import { withFigures } from "./serverFigures";
import { PANE_KEYS, paneKey } from "./shortcuts";
import { type Direction, focusedOf, neighbour, panesOf, resized, swapped, tiled, withSizes } from "./panes";
import { CONNECTIONS, HIDDEN, KUBERNETES, pressed, type SidePanel, TRANSFERS, toggled, type View } from "./sidePanel";
import { activeCount } from "./transfers";
import { bindings, type CommandId, commandFor, isShellKey, keysOf, keysText, needsTab, onMac, setKeysInForce, setSnippetKeysInForce } from "./keymap";
import { moveRegion, rememberFocus } from "./regions";
import { RunnerDialog } from "./components/RunnerDialog";
import { SnippetDialog } from "./components/SnippetDialog";
import { boundSnippets, buttons, type Offered, offeredAll, type Snippet, type TeamSnippet } from "./snippets";
import { CommandPalette } from "./components/CommandPalette";
import { CommandBar } from "./components/CommandBar";
import { HostKeyOffers } from "./components/HostKeyOffers";
import { useAtHand } from "./components/AtHand";
import { ReviewChanges } from "./components/ReviewChanges";
import { openingOf, serversMenu, teamOfServer } from "./atHand";
import type { SidebarRequest } from "./components/Sidebar";
import { chooseTheme } from "./theme";
import { checksOnStart, type Offer, offered, type UpdateState } from "./updates";
import { asksValues } from "./values";
import { isWatched, seen, sessionsInView, tabTell, type Tells, toldByState, type Told, withTold, withWatch, without } from "./tell";
import { type MovedTab, movedOf, newestOnly, tabOfMoved } from "./windows";
import { restoreWindow, savedOf, waitingPanes, WindowMoves } from "./workspace";
import type { Finish } from "./finish";
import { filesSizes, restoredSizes } from "./filesPanel";

/** How long the layout stays still before it is saved: a divider being dragged saves once. */
const LAYOUT_SAVE_DELAY_MS = 400;

/** The size a session opens at, before its terminal has fitted its pane and said its own. */
const OPENING_SIZE = { cols: 120, rows: 32 };

/** The side panel's containers are this machine's (SSH-183). */
const THIS_MACHINE_PANEL: ContainersOf = { kind: "local" };
const THIS_MACHINE_KUBE_PANEL: PodsOf = { kind: "local" };

/** The window: the activity bar, the side panel, and the tab strip over the sessions. The
 *  settings it applies are what the configuration last saved, from any window (SSH-48); the
 *  sessions' states are the core's, as it announces them (SSH-20). */
export default function App({ initial }: { initial: SettingsState_Serialize | null }) {
  const { t } = useTranslation("shell");
  const [panel, setPanel] = useState<SidePanel>(CONNECTIONS);
  /** The MCP agents page's section, kept while the app runs. */
  const [mcpSection, setMcpSection] = useState<McpSection>("configuration");
  const transfers = useTransfers();
  const forwards = useForwards();
  const tools = useTools();
  const [tabs, setTabs] = useState<Tabs>(NO_TABS);
  const [settings, setSettings] = useState<Settings | null>(initial?.settings ?? null);
  const [settingsProblem, setSettingsProblem] = useState<FileProblemItem | null>(initial?.problem ?? null);
  const [states, setStates] = useState<ReadonlyMap<number, SessionStateItem>>(new Map());
  // The connection each session was opened on, as the core listed or announced it (in any
  // window): with `states`, which connections the tree marks as connected (SSH-196).
  const [sessionConnections, setSessionConnections] = useState<ReadonlyMap<number, ConnectionKey | null>>(new Map());
  // The legacy algorithms each session is connected with, as the core named them (ADR-019).
  const [legacy, setLegacy] = useState<ReadonlyMap<number, readonly string[]>>(new Map());
  // What each session's options did (SSH-71): a forwarded agent, what the server refused.
  const [notices, setNotices] = useState<ReadonlyMap<number, readonly SessionNoticeItem[]>>(new Map());
  // The color schemes (SSH-49), and the one each tab's connection names in its files (`null`:
  // the person's default). A scheme edited in Settings is here as it is edited.
  const [schemes, setSchemes] = useState<readonly SchemeItem[]>([]);
  // The palette's "Search the scrollback" (SSH-49): the pane asked, and how many times.
  const [searchAsked, setSearchAsked] = useState<{ readonly pane: number; readonly times: number }>({ pane: -1, times: 0 });
  const [tabSchemes, setTabSchemes] = useState<ReadonlyMap<number, string | null>>(new Map());
  // The highlighting rules each tab's connection names in its files (TERM-14; `null`: the ones
  // on in the settings).
  const [tabHighlights, setTabHighlights] = useState<ReadonlyMap<number, readonly string[] | null>>(new Map());
  const reloadSchemes = () => {
    void commands.colorSchemes().then((result) => {
      if (result.status === "ok") setSchemes(result.data.schemes);
    });
  };
  // The key exchange each hop of each session agreed (AUTH-10), as the core announced it: the
  // indicator beside a session's status says whether it is post-quantum.
  const [exchanges, setExchanges] = useState<ReadonlyMap<number, Agreed>>(new Map());
  // The post-quantum host keys each session offers (ADR-029), as the core announced them.
  const [keyOffers, setKeyOffers] = useState<ReadonlyMap<number, readonly HostKeyOfferItem[]>>(new Map());
  // Each session's server's CPU, memory and disk (ADR-041), where the person turned them on.
  const [figures, setFigures] = useState<ReadonlyMap<number, ServerFiguresItem>>(new Map());
  // A password the person asked to remember that the keychain did not keep, per session, until
  // the person dismisses it (SSH-155): the session goes on, and the person must know.
  const [notSaved, setNotSaved] = useState<ReadonlyMap<number, string>>(new Map());
  const dismissNotSaved = (session: number) =>
    setNotSaved((current) => {
      const next = new Map(current);
      next.delete(session);
      return next;
    });
  // A session log that could not be written, per session, until the person dismisses it
  // (SSH-50): the session goes on, and nothing more of it is written.
  const [logFailed, setLogFailed] = useState<ReadonlyMap<number, string>>(new Map());
  const dismissLogFailed = (session: number) =>
    setLogFailed((current) => {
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
  const [confirmClose, setConfirmClose] = useState<{
    readonly ids: readonly number[];
    readonly live: number;
    readonly name: string;
    /** The window closes once they are (SSH-41). */
    readonly window?: boolean;
  } | null>(null);
  /** The app's other windows, which a tab can be moved to (SSH-41). */
  const [windows, setWindows] = useState<readonly WindowItem[]>([]);
  /** The tab being renamed. */
  const [renaming, setRenaming] = useState<number | null>(null);
  /** The command palette (SSH-47). */
  const [paletteOpen, setPaletteOpen] = useState(false);
  /** The person's snippets (SSH-73), the trusted team folders' (ADR-031: no keys, no buttons),
   *  and the one whose dialog is open. */
  const [snippets, setSnippets] = useState<readonly Snippet[]>([]);
  const [teamSnippets, setTeamSnippets] = useState<readonly TeamSnippet[]>([]);
  /** The command runner (SSH-139), when it is open, with the folder it opened on. */
  const [runner, setRunner] = useState<{ readonly folder: { readonly team: string | null; readonly path: string } | null } | null>(null);
  const [sendingSnippet, setSendingSnippet] = useState<Offered | null>(null);
  const reloadSnippets = () =>
    void commands.listSnippets().then((result) => {
      if (result.status !== "ok") return;
      setSnippets(result.data.snippets);
      setTeamSnippets(result.data.team);
    });
  /** The command bar (SSH-44, WORK-5), under the workspace while it is open. */
  const [commandBarOpen, setCommandBarOpen] = useState(false);
  /** A dialog of the connections' panel a command asked for, until the panel takes it; `n` makes
   *  each ask a new one. */
  const [sidebarRequest, setSidebarRequest] = useState<SidebarRequest | null>(null);
  const askSidebar = (kind: Exclude<SidebarRequest["kind"], "tool" | "import">) => {
    setPanel(CONNECTIONS);
    setSidebarRequest((current) => ({ kind, n: (current?.n ?? 0) + 1 }));
  };
  const askImport = (source: ImportSourceItem) => {
    setPanel(CONNECTIONS);
    setSidebarRequest((current) => ({ kind: "import", source, n: (current?.n ?? 0) + 1 }));
  };
  // A connection that needs values the person has not given, asked before it opens (SSH-85).
  const [asking, setAsking] = useState<{
    readonly connection: Connection;
    readonly missing: MissingValuesItem;
    /** What opens once they are given: a session, or the server's files alone. */
    readonly then: "session" | "files";
  } | null>(null);
  // Updates (SSH-76): what the last check found, whether its notice was put off, and the
  // update being installed.
  const [update, setUpdate] = useState<UpdateState>({ kind: "unknown" });
  const [noticeLater, setNoticeLater] = useState(false);
  const [installing, setInstalling] = useState<Offer | null>(null);
  const checkForUpdate = async () => {
    setUpdate({ kind: "checking" });
    const result = await commands.checkForUpdate();
    setUpdate(result.status === "ok" ? { kind: "checked", result: result.data } : { kind: "failed", text: errorText(t, "checkUpdate", result.error) });
  };
  // What the listeners below read without being made again.
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const statesRef = useRef(states);
  const sessionConnectionsRef = useRef(sessionConnections);
  sessionConnectionsRef.current = sessionConnections;
  statesRef.current = states;
  const settingsRef = useRef(settings);
  settingsRef.current = settings;

  // What last had the focus in each region of the window, to give it back there (SSH-209).
  const regionFocus = useRef(new WeakMap<Element, HTMLElement>());
  useEffect(() => {
    const onFocus = (event: FocusEvent) => rememberFocus(document, event.target, regionFocus.current);
    document.addEventListener("focusin", onFocus);
    return () => document.removeEventListener("focusin", onFocus);
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return;
      // A focused terminal keeps the keys a shell reads (docs/ui-guidelines.md, SSH-47).
      const inTerminal = event.target instanceof Element && event.target.closest(".xterm") !== null;
      const keys = keysOf(event);
      const command = commandFor(keys, keysRef.current);
      // While a dialog is open, no shortcut acts on what is behind it: a snippet's keys would send
      // it to a session the person is not looking at (SSH-379). The regions' go only between the
      // dialog and the agents' calls waiting for approval (SSH-351).
      if (document.querySelector("dialog[open]") !== null && command !== "next_region" && command !== "previous_region") return;
      const snippet = keys === null ? undefined : snippetKeysRef.current.get(keys);
      if (command !== null && keys !== null && !(inTerminal && isShellKey(keys))) {
        event.preventDefault();
        runRef.current(command);
      } else if (snippet !== undefined && keys !== null && !(inTerminal && isShellKey(keys))) {
        // A snippet's keys send it to the session in front (SSH-73).
        event.preventDefault();
        quickSendRef.current(snippet);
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

  // The window is usable once its first frame is drawn: said once, for the performance budgets
  // (SSH-77, PERF-1); the app ignores it unless asked to report it.
  useEffect(() => {
    requestAnimationFrame(() => requestAnimationFrame(() => void commands.pageReady()));
  }, []);

  // The main window looks for an update once, at start, when the settings say so; a failure
  // then is kept for the Updates category and interrupts nothing.
  useEffect(() => {
    if (checksOnStart(getCurrentWebviewWindow().label, settingsRef.current?.checkUpdatesOnStart ?? false)) void checkForUpdate();
  }, []);
  useEffect(reloadSchemes, []);

  // Which scheme and highlighting rules each tab's connection names: asked once per tab, and
  // again whenever the files change (an edit, a pull).
  const schemeKeys = tabs.tabs.map((tab) => `${tab.id} ${tab.key.folder ?? ""} ${tab.key.id}`).join("\n");
  const [filesChanged, setFilesChanged] = useState(0);
  // Counted once more when this window listens: what was read before may have changed since.
  useEffect(() => onceListening((changed) => events.connectionsChanged.listen(changed), () => setFilesChanged((n) => n + 1)), []);
  // A server was moved, or a folder of the tree renamed or moved, from any window: this one's tabs
  // of its servers follow, and with them the layout it is restored with. Kept too, for the
  // saved tabs still on their way (`restoreWindow`).
  const [moves] = useState(() => new WindowMoves());
  useEffect(() => {
    const listening = events.connectionsMoved.listen(({ payload }) => setTabs(moves.hear(payload as ConnectionsMoved_Serialize)));
    moves.listening = listening;
    return () => {
      void listening.then((unlisten) => unlisten());
    };
  }, []);
  // The snippets at the start, and again when the files change: a team folder's snippets follow
  // a pull, trusting the folder and accepting a review (ADR-031).
  useEffect(reloadSnippets, [filesChanged]);
  useEffect(() => {
    for (const tab of tabsRef.current.tabs) {
      void commands.connectionScheme(tab.key).then((result) => {
        const scheme = result.status === "ok" ? result.data : null;
        setTabSchemes((current) => (current.get(tab.id) === scheme && current.has(tab.id) ? current : new Map(current).set(tab.id, scheme)));
      });
      void commands.connectionHighlight(tab.key).then((result) => {
        const rules = result.status === "ok" ? result.data : null;
        setTabHighlights((current) => new Map(current).set(tab.id, rules));
      });
    }
  }, [schemeKeys, filesChanged]);

  // Every window hears what any of them saved, and applies it. The settings this window started
  // with were read before it listened: once it listens, they are read again, so a change saved
  // in between (by another window, while this one opened) is not missed, and a read older than
  // a change it heard meanwhile is dropped (`followSettings`).
  useEffect(
    () =>
      followSettings(
        (heard) => events.settingsChanged.listen((event) => heard({ settings: event.payload.settings, problem: null })),
        async () => {
          const result = await commands.getSettings();
          return result.status === "ok" ? result.data : null;
        },
        ({ settings: next, problem }) => {
          setSettings(next);
          setSettingsProblem(problem);
          chooseTheme(next.theme);
          applyLanguage(next.language);
        },
      ),
    [],
  );

  /** The core's input groups (ADR-009), read again at each change it announces and once this
   *  window listens (`followGroups`): the latest answer wins. Every member's pane is marked
   *  from them. */
  const [inputGroups, setInputGroups] = useState<readonly InputGroupItem[]>([]);
  const [followedGroups] = useState(() =>
    followGroups(async () => {
      const result = await commands.inputGroups();
      return result.status === "ok" ? result.data : null;
    }, setInputGroups),
  );
  const readGroups = useRef(followedGroups);
  useEffect(() => readGroups.current(), []);
  const groupsRef = useRef(inputGroups);
  groupsRef.current = inputGroups;
  /** What the person asked to be told, and what they were told and have not looked at yet
   *  (SSH-307): the marks of the tabs. The ref is changed first, so two things that happen at
   *  once are told once. */
  const [tells, setTells] = useState<Tells>(new Map());
  const tellsRef = useRef(tells);
  const changeTells = (change: (now: Tells) => Tells) => {
    tellsRef.current = change(tellsRef.current);
    setTells(tellsRef.current);
  };
  const [windowInFront, setWindowInFront] = useState(() => document.hasFocus());
  useEffect(() => {
    const look = () => setWindowInFront(document.hasFocus());
    window.addEventListener("focus", look);
    window.addEventListener("blur", look);
    // It may have changed since the first drawing.
    look();
    return () => {
      window.removeEventListener("focus", look);
      window.removeEventListener("blur", look);
    };
  }, []);
  /** The sessions in front of the person: a page that covers the tabs covers them all. */
  const inView = useMemo(() => sessionsInView(tabs, windowInFront && panel.kind !== "agents"), [tabs, windowInFront, panel.kind]);
  const inViewRef = useRef(inView);
  inViewRef.current = inView;
  useEffect(() => changeTells((now) => seen(now, inView)), [inView]);
  /** Tells the person that `what` happened in `session`, unless they are looking at it: its tab is
   *  marked, and the app shows a system notification if the settings ask for them. */
  const tell = (session: number, what: Told) => {
    const looking = inViewRef.current.has(session);
    changeTells((now) => withTold(now, session, what, looking));
    if (!looking) void commands.notifySession(session, what);
  };

  /** A question or a refusal while sessions join an input group (SSH-43). */
  const [grouping, setGrouping] = useState<Grouping>({ kind: "none" });

  // The core's sessions: every change it announces, and the list once this window listens, so a
  // change made while it opened is not missed; a part of a session an event changed while the
  // list was on its way keeps the event's value (`followSessions`).
  useEffect(
    () =>
      followSessions(
        (heard) => events.sessionEvent.listen(({ payload }) => heard(payload)),
        async () => {
          // The groups read when this window opened may predate a change announced before it
          // listened (a group made in another window while this one opened): read them again.
          readGroups.current();
          const result = await commands.listSessions();
          return result.status === "ok" ? result.data : null;
        },
        (payload) => {
          if (payload.event === "groupChanged") {
            readGroups.current();
            return;
          }
          if (payload.event === "legacyAlgorithms") {
            setLegacy((current) => new Map(current).set(payload.session, payload.algorithms));
            return;
          }
          if (payload.event === "notices") {
            setNotices((current) => new Map(current).set(payload.session, payload.notices));
            return;
          }
          if (payload.event === "keyExchanges") {
            setExchanges((current) =>
              new Map(current).set(payload.session, { hops: payload.exchanges, throughout: payload.postQuantumThroughout }),
            );
            return;
          }
          if (payload.event === "hostKeyOffers") {
            setKeyOffers((current) => new Map(current).set(payload.session, payload.offers));
            return;
          }
          if (payload.event === "serverFigures") {
            setFigures((current) => withFigures(current, payload.session, payload.figures));
            return;
          }
          if (payload.event === "secretNotSaved") {
            setNotSaved((current) => new Map(current).set(payload.session, payload.message));
            return;
          }
          if (payload.event === "sessionLogFailed") {
            setLogFailed((current) => new Map(current).set(payload.session, payload.message));
            return;
          }
          if (payload.event === "logLine") {
            setLogs((current) => new Map(current).set(payload.session, [...(current.get(payload.session) ?? []), payload.line]));
            return;
          }
          if (payload.event === "opened") {
            const opened = payload.session;
            setSessionConnections((current) => new Map(current).set(opened.session, opened.connection));
          }
          if (payload.event === "removed") {
            changeTells((now) => without(now, [payload.session]));
            setSessionConnections((current) => {
              if (!current.has(payload.session)) return current;
              const next = new Map(current);
              next.delete(payload.session);
              return next;
            });
            dismissNotSaved(payload.session);
            dismissLogFailed(payload.session);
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
            setNotices((current) => {
              if (!current.has(payload.session)) return current;
              const next = new Map(current);
              next.delete(payload.session);
              return next;
            });
            setKeyOffers((current) => {
              if (!current.has(payload.session)) return current;
              const next = new Map(current);
              next.delete(payload.session);
              return next;
            });
            setFigures((current) => withFigures(current, payload.session, null));
            setExchanges((current) => {
              if (!current.has(payload.session)) return current;
              const next = new Map(current);
              next.delete(payload.session);
              return next;
            });
          }
          if (payload.event === "changed") {
            // An option, on by default (SSH-263): a session that ends on its own with a clean exit
            // closes its pane as closing it by hand does, without the question, and the tab with
            // its last pane. After a failure, a lost connection or another status the pane stays.
            const session = payload.session;
            // What the person asked to be told about a session of this window (SSH-307). Its
            // pane stays when they are not looking: closed, it would have no tab to say it on.
            const told = tabOfSession(tabsRef.current, session)
              ? toldByState(payload.state, isWatched(tellsRef.current, session), settingsRef.current?.tellLostConnections ?? false)
              : null;
            const unseen = told !== null && !inViewRef.current.has(session);
            if (told !== null) tell(session, told);
            // Connecting again, from its tab's menu: what was told of the last time is over.
            if (payload.state.state === "connecting") changeTells((now) => without(now, [session]));
            const pane = unseen ? null : paneClosedOnEnd(tabsRef.current, session, payload.state, settingsRef.current?.closeOnCleanExit ?? false);
            if (pane !== null) {
              void commands.closeSession(session);
              setTabs((tabs) => closed(tabs, pane));
            }
          }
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
              case "onConnection":
                break;
              default: {
                const unknown: never = payload;
                return unknown;
              }
            }
            return next;
          });
        },
        (sessions, heard) => {
          setStates((current) => withListed(current, sessions, "state", (session) => session.state, heard));
          setSessionConnections((current) => withListed(current, sessions, "connection", (session) => session.connection, heard));
          setLegacy((current) =>
            withListed(current, sessions, "legacy", (session) => (session.legacyAlgorithms.length > 0 ? session.legacyAlgorithms : undefined), heard),
          );
          setNotices((current) =>
            withListed(current, sessions, "notices", (session) => (session.notices.length > 0 ? session.notices : undefined), heard),
          );
          setKeyOffers((current) =>
            withListed(current, sessions, "offers", (session) => (session.hostKeyOffers.length > 0 ? session.hostKeyOffers : undefined), heard),
          );
          setFigures((current) => withListed(current, sessions, "figures", (session) => session.serverFigures ?? undefined, heard));
          setExchanges((current) =>
            withListed(
              current,
              sessions,
              "exchanges",
              (session) => (session.keyExchanges.length > 0 ? { hops: session.keyExchanges, throughout: session.postQuantumThroughout } : undefined),
              heard,
            ),
          );
        },
      ),
    [],
  );

  /** Opens a connection in a new tab; first, every value it needs that the person has not
   *  given is asked, together, once (TEAM-8). One the core refuses to look at (an untrusted or
   *  changed team folder) opens, and its tab says why. */
  const openConnection = (connection: Connection) => askValuesThen(connection, "session");
  // Which sessions this window shows now: the core reads a server's CPU, memory and disk only
  // while somebody can see them (ADR-041). A page the system hides shows none; that a window is
  // minimised, which not every system tells its page, is the app's to notice.
  const onScreen = [...sessionsInView(tabs, panel.kind !== "agents")].join(",");
  useEffect(() => {
    const report = () => {
      const sessions = document.hidden || onScreen === "" ? [] : onScreen.split(",").map(Number);
      void commands.sessionsInView(sessions);
    };
    report();
    document.addEventListener("visibilitychange", report);
    return () => document.removeEventListener("visibilitychange", report);
  }, [onScreen]);

  // The pinned and recent servers (SSH-137): the side panel, the palette and the Servers menu
  // open them the same way, after the review of a team folder with changes waiting.
  const { tree: serversTree, atHand } = useAtHand();
  // A team folder's changes, reviewed before what waits on them opens: a server, or a cluster
  // entry (SSH-199).
  const [reviewing, setReviewing] = useState<{ readonly root: string; readonly name: string; readonly then: () => void } | null>(null);
  // The side panel's Kubernetes view: the person's clusters, or a cluster entry opened from the
  // tree, at its context, namespace and pods (SSH-199). `opened` counts openings, so opening an
  // entry again starts it afresh.
  const [kubeOf, setKubeOf] = useState<PodsOf>(THIS_MACHINE_KUBE_PANEL);
  const [kubeOpened, setKubeOpened] = useState(0);
  // Leaving the view leaves the entry: the activity bar and the palette show the person's own.
  useEffect(() => {
    if (panel.kind !== "kubernetes") setKubeOf(THIS_MACHINE_KUBE_PANEL);
  }, [panel.kind]);
  // A cluster entry's missing values, asked before it opens (TEAM-8).
  const [askingCluster, setAskingCluster] = useState<{ readonly cluster: Cluster; readonly names: readonly string[] } | null>(null);
  /** Opens a cluster entry in the Kubernetes view once it resolves: a change of its team folder
   *  is reviewed first, and the values it misses are asked first; then it opens. Says why it did
   *  not open, or `null`. */
  const openCluster = async (cluster: Cluster): Promise<string | null> => {
    const result = await commands.openCluster(cluster.key);
    if (result.status === "ok") {
      const servers = serversTree ? [serversTree.root, ...serversTree.teams.map((team) => team.root)].flatMap(serversUnder) : [];
      setKubeOf({ kind: "cluster", tab: clusterHost(result.data, servers), opened: result.data });
      setKubeOpened((n) => n + 1);
      setPanel(KUBERNETES);
      return null;
    }
    const error = result.error;
    if (error.kind === "teamFolderChanged") {
      const team = serversTree?.teams.find((candidate) => candidate.item.root === error.folder);
      setReviewing({ root: error.folder, name: team?.item.name ?? error.folder, then: () => void openCluster(cluster) });
      return null;
    }
    if (error.kind === "notOpened" && error.reason.kind === "missingVariables") {
      // Asked by name, as `user.toml` keeps them: the core's own list, not the reason's text.
      const missing = await commands.clusterMissingValues(cluster.key);
      if (missing.status === "ok" && missing.data.length > 0) {
        setAskingCluster({ cluster, names: missing.data });
        return null;
      }
    }
    return errorText(t, "openCluster", error);
  };
  /** Starts a server's tool (SSH-128) in the connections' panel, which says why when the core
   *  refuses it. */
  const startToolOf = (key: ConnectionKeyItem_Serialize, tool: string) => {
    setPanel(CONNECTIONS);
    setSidebarRequest((current) => ({ kind: "tool", key, tool, n: (current?.n ?? 0) + 1 }));
  };
  /** Opens a server as the tree does: in the tool that opens instead of a terminal, else in a
   *  terminal. */
  const openServer = (connection: Connection) => {
    const opener = openerOf(connection);
    if (opener !== null) startToolOf(connection.key, opener.name);
    else openConnection(connection);
  };
  const openAtHand = async (connection: Connection) => {
    const teams = serversTree?.teams ?? [];
    const team = teamOfServer(connection, teams);
    // A team folder's changes as the core reads them now (SSH-242): an untrusted or unreachable
    // folder has none to review, and the core says why its server does not connect.
    const review = team === null ? null : await commands.teamFolderReview(team.item.root);
    const opening = openingOf(connection, teams, review?.status === "ok" ? review.data.length : null);
    switch (opening.kind) {
      case "open":
        openServer(connection);
        return;
      case "review":
        setReviewing({ root: opening.team.item.root, name: opening.team.item.name, then: () => openServer(connection) });
        return;
      default: {
        const unknown: never = opening;
        return unknown;
      }
    }
  };
  const openAtHandRef = useRef(openAtHand);
  openAtHandRef.current = openAtHand;
  const menuNodes = useMemo(() => serversMenu(atHand, serversTree, t("atHand.menuEmpty")), [atHand, serversTree, t]);
  /** The title bar's Servers menu opens each time the palette's "Servers menu" raises this. */
  const [serversRequest, setServersRequest] = useState(0);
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
  /** What was removed from the path of the connection just saved here (ADR-040), for the tree to say. */
  const [treeSaid, setTreeSaid] = useState<Notice | null>(null);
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

  /** The pane whose host's containers are shown beside it (SSH-95), if any. */
  const [containersFor, setContainersFor] = useState<number | null>(null);
  /** The pane whose host's Kubernetes is shown beside it (SSH-100), if any. */
  const [podsFor, setPodsFor] = useState<number | null>(null);

  /** Opens a pod's session through the host of `host`'s connection (SSH-100), or the person's
   *  own `kubectl` for `LOCAL_KUBE_HOST` (SSH-101), in a pane beside it or in a tab of its own:
   *  its shell or its logs. Says why it did not open. */
  const openPod = async (host: Tab, pod: PodTab, where: OpenIn): Promise<CommandError | null> => {
    const result = await commands.openPodSession(podKey(host), pod, OPENING_SIZE);
    if (result.status === "error") return result.error;
    const tab = podTab(host, pod, result.data, newTabId());
    setTabs((now) => (where === "pane" ? splitTab(now, host.id, "row", tab) : addedTab(now, tab)));
    return null;
  };

  /** Opens a pod's files on their own (SSH-105): a pane beside `host` or a tab with no terminal,
   *  its explorer reaching the pod's container through the host's `kubectl`. */
  const openPodFiles = (host: Tab, pod: PodTab, where: OpenIn) => {
    const tab = podFilesTab(host, pod, newTabId());
    setTabs((now) => (where === "pane" ? splitTab(now, host.id, "row", tab) : addedTab(now, tab)));
  };

  /** Opens every running pod of `workload` (SSH-100, CONT-8): one tab, a pane each, all in one
   *  input group, so a line typed in one reaches every one. Says why it did not open. */
  const openWorkload = async (host: Tab, context: string, namespace: string, workload: WorkloadItem, agreed: boolean): Promise<CommandError | null> => {
    const result = await commands.openWorkload(podKey(host), context, namespace, workload.selector, agreed, OPENING_SIZE);
    if (result.status === "error") return result.error;
    const ids = result.data.pods.map(() => newTabId());
    setTabs((now) => workloadOpened(now, host, result.data, ids));
    readGroups.current();
    return null;
  };

  /** Whether this machine has Docker or Podman (SSH-183): asked once, without running it. Its
   *  containers are shown nowhere without one. */
  const [localEngine, setLocalEngine] = useState(false);
  useEffect(() => {
    void commands.localEngine().then((result) => setLocalEngine(result.status === "ok" && result.data !== null));
  }, []);
  /** Whether the settings' `kubectl` is on this machine (SSH-101): the person's clusters have a
   *  view only then. Asked again when the settings change, since they name it. */
  const [localKubectl, setLocalKubectl] = useState(false);
  /** The agents' proposals of connections waiting for the person's review (ADR-035, SSH-276):
   *  read once this window listens and whenever the app hears they changed, which it notices
   *  while it runs. */
  const [proposals, setProposals] = useState<readonly WaitingProposalItem[]>([]);
  useEffect(
    () =>
      followChanges(
        (changed) => events.proposalsChanged.listen(changed),
        async () => {
          const result = await commands.waitingProposals();
          return result.status === "ok" ? result.data : undefined;
        },
        setProposals,
      ),
    [],
  );
  /** A view's button or shortcut pressed. The MCP agents page opens on its Activity while
   *  proposals wait, since the button's mark counts them. */
  const pressView = (view: View) => {
    if (view === "agents" && panel.kind !== "agents" && proposals.length > 0) setMcpSection("activity");
    setPanel((current) => pressed(current, view));
  };
  // Opening or switching a tab (from the title bar's Servers, the palette, a shortcut…) leaves
  // the MCP agents page for the workspace, as SpelaionDB's MCP page does.
  const tabCount = tabs.tabs.length;
  useEffect(() => {
    setPanel((current) => (current.kind === "agents" ? CONNECTIONS : current));
  }, [tabs.active, tabCount]);
  const kubectlSettings = settings ? JSON.stringify([settings.kubectl, settings.kubeconfig]) : null;
  useEffect(() => {
    if (kubectlSettings === null) return;
    void commands.localKubectl().then((result) => setLocalKubectl(result.status === "ok" && result.data));
  }, [kubectlSettings]);

  /** Opens `container`'s session where it runs: on the host of `of`'s connection, or on this
   *  machine (SSH-183). */
  const containerSession = (of: Tab, container: ContainerTab) => {
    switch (container.on) {
      case "host":
        return commands.openContainerSession(of.key, container.engine, container.name, container.session, OPENING_SIZE);
      case "local":
        return commands.openLocalContainerSession(container.engine, container.name, container.session, OPENING_SIZE);
      default: {
        const unknown: never = container.on;
        return unknown;
      }
    }
  };

  /** Opens a container's session of `host`'s server, in a pane beside it or in a tab of its own
   *  (SSH-95): its shell or its logs, on the host's connection. Says why it did not open. */
  const openContainer = async (host: Tab, container: ContainerTab, where: OpenIn): Promise<CommandError | null> => {
    const result = await containerSession(host, container);
    if (result.status === "error") return result.error;
    const id = newTabId();
    const tab = containerTab(host, container, result.data, id);
    setTabs((now) => (where === "pane" ? splitTab(now, host.id, "row", tab) : addedTab(now, tab)));
    return null;
  };

  /** Opens a session of one of this machine's containers in a tab of its own (SSH-183). */
  const openLocalContainer = async (container: ContainerTab): Promise<CommandError | null> => {
    const result = await commands.openLocalContainerSession(container.engine, container.name, container.session, OPENING_SIZE);
    if (result.status === "error") return result.error;
    const tab = localContainerTab(container, result.data, newTabId());
    setTabs((now) => addedTab(now, tab));
    return null;
  };
  /** Opens a container's files on their own (SSH-97): a pane or tab with no terminal, its
   *  explorer reaching them through the host's engine. */
  const openContainerFiles = (host: Tab, container: { readonly engine: ContainerTab["engine"]; readonly name: string }, where: OpenIn) => {
    const tab = containerFilesTab(host, container, newTabId());
    setTabs((now) => (where === "pane" ? splitTab(now, host.id, "row", tab) : addedTab(now, tab)));
  };

  /** Opens a shell of this computer (SSH-108), the one the settings name or the system's own:
   *  in a tab of its own (`null`), or in a pane beside the focused pane of tab `beside.leader`.
   *  A shell that cannot start says why in its tab. */
  const openLocalShell = (beside: { readonly leader: number; readonly direction: Direction } | null) => {
    void commands.openLocalShell(OPENING_SIZE).then((result) => {
      const id = newTabId();
      const tab =
        result.status === "ok"
          ? localShellTab(result.data.name, { kind: "open", session: result.data.session }, id)
          : localShellTab(t("localShell.name"), { kind: "refused", message: errorText(t, "open", result.error) }, id);
      setTabs((now) => {
        if (beside === null) return addedTab(now, tab);
        const focused = focusedOf(now.groups, beside.leader);
        // The tab it was asked beside may have closed while the shell started.
        return now.tabs.some((candidate) => candidate.id === focused)
          ? splitTab(now, focused, beside.direction, tab)
          : addedTab(now, tab);
      });
    });
  };

  const duplicateTab = (id: number) => {
    const focused = focusedOf(tabsRef.current.groups, id);
    const tab = tabsRef.current.tabs.find((candidate) => candidate.id === focused);
    if (!tab) return;
    if (isLocalShellTab(tab)) {
      // No file holds the settings' shell: a new one is started.
      openLocalShell(null);
      return;
    }
    if (tab.container && tab.session.kind !== "noTerminal") {
      void openContainer(tab, tab.container, "tab");
      return;
    }
    if (tab.pod && tab.session.kind !== "noTerminal") {
      void openPod(tab, tab.pod, "tab");
      return;
    }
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
  /** The sessions of a tab's panes, in their order: what "all panes of a tab" puts in a group. */
  const sessionsOfTab = (leader: number): number[] =>
    panesOf(tabsRef.current.groups, leader).flatMap((id) => {
      const pane = tabsRef.current.tabs.find((candidate) => candidate.id === id);
      const session = pane ? sessionOf(pane) : null;
      return session === null ? [] : [session];
    });

  /** Puts `sessions` in the input group `group`, or in a new one (`null`), one after another
   *  (ADR-009, SSH-43). The core refuses a server that asks first until the person agreed:
   *  those are gathered and one question names them all; `agreed` is that question's yes. */
  const joinSessions = async (sessions: readonly number[], group: number | null, agreed: boolean): Promise<number | null> => {
    let into = group;
    let size = group === null ? 0 : (groupsRef.current.find((candidate) => candidate.group === group)?.members.length ?? 0);
    const asking: { readonly session: number; readonly name: string }[] = [];
    for (const session of joinOrder(groupsRef.current, sessions, group)) {
      const result = await commands.joinGroup(session, into, agreed);
      if (result.status === "ok") {
        into = result.data;
        size += 1;
      } else if (result.error.kind === "groupMustAsk" && !agreed) {
        asking.push({ session, name: result.error.name });
      } else {
        setGrouping({ kind: "failed", text: errorText(t, "joinGroup", result.error) });
        return into;
      }
    }
    if (asking.length > 0) setGrouping({ kind: "asking", group: into, asking, next: [], size: size + asking.length });
    return into;
  };

  /** Answers the question before a server that asks first joins (ADR-009): a yes joins it; then
   *  the next server waiting asks its own question, one after another (SSH-138). */
  const answerJoin = async (yes: boolean) => {
    if (grouping.kind !== "asking") return;
    const { asking, group, next, size } = grouping;
    setGrouping({ kind: "none" });
    const into = yes ? await joinSessions(asking.map((asked) => asked.session), group, true) : group;
    const [first, ...rest] = next;
    if (first) setGrouping({ kind: "asking", group: into, asking: [first], next: rest, size: yes ? size + 1 : size });
  };

  /** The servers asked to open at once, above the number the settings say: their list, before
   *  anything opens (SSH-138). */
  const [openingMany, setOpeningMany] = useState<OpenMany | null>(null);
  /** Opens several servers at once (SSH-138, WORK-10): only those that open in a terminal, and
   *  above the settings' number only once the person said yes to their list. */
  const requestOpenMany = (servers: readonly Connection[], as: OpenAs, group: boolean) => {
    const list = openable(servers, (connection) => openerOf(connection) !== null);
    if (list.length === 0) return;
    if (asksBeforeOpening(list.length, settingsRef.current?.openAskAbove ?? 10)) setOpeningMany({ servers: list, as, group });
    else void openMany({ servers: list, as, group });
  };
  /** The state session `session` reaches once its connecting is over (SSH-138): the core opens a
   *  session at once and connects it after, so a turn of "open several" lasts until this. */
  const whenSettled = (session: number) =>
    new Promise<SessionStateItem>((resolve) => {
      let done = false;
      const finish = (state: SessionStateItem) => {
        if (done || !settled(state)) return;
        done = true;
        void listening.then((stop) => stop());
        resolve(state);
      };
      const listening = events.sessionEvent.listen(({ payload }) => {
        if (payload.event === "changed" && payload.session === session) finish(payload.state);
        else if (payload.event === "removed" && payload.session === session) finish({ state: "closed" });
      });
      // What it is already, once the events are heard: it may have settled before.
      void listening
        .then(() => commands.listSessions())
        .then((result) => {
          const found = result.status === "ok" ? result.data.find((item) => item.session === session) : undefined;
          finish(found ? found.state : { state: "closed" });
        });
    });
  /** Every tab or pane is there at once, each showing its own state; their sessions start a
   *  few at a time, so one that fails or waits for a question holds only its pane. In one input
   *  group, each joins as it connects; a server that asks first is asked once all have opened,
   *  one after another, so its question never stacks on a connection's. Nothing is retried. */
  const openMany = async ({ servers, as, group }: OpenMany) => {
    const ids = servers.map(() => newTabId());
    setTabs((now) => openedMany(now, servers, ids, as));
    let into: number | null = null;
    let joined = 0;
    const asking: { readonly session: number; readonly name: string }[] = [];
    // Joins go one after another: the first one makes the group the others join.
    let joins: Promise<void> = Promise.resolve();
    const join = (session: number) => {
      joins = joins.then(async () => {
        const result = await commands.joinGroup(session, into, false);
        if (result.status === "ok") {
          into = result.data;
          joined += 1;
        } else if (result.error.kind === "groupMustAsk") {
          asking.push({ session, name: result.error.name });
        }
        // A session that ended before it joined stays out; its pane says why.
      });
      return joins;
    };
    const items = servers.map((connection, index) => ({ connection, id: ids[index] ?? -1 }));
    await inTurns(items, OPEN_AT_ONCE, async ({ connection, id }) => {
      const result = await commands.openSession(connection.key, OPENING_SIZE);
      setTabs((now) =>
        withSession(
          now,
          id,
          result.status === "ok" ? { kind: "open", session: result.data } : { kind: "refused", message: errorText(t, "open", result.error) },
        ),
      );
      if (result.status !== "ok") return;
      // The turn lasts until it connected or failed. One that did not connect (its host
      // unreachable) stays out of the group: its pane says why, and the person may add it later.
      const state = await whenSettled(result.data);
      if (group && state.state === "connected") await join(result.data);
    });
    await joins;
    if (!group) return;
    readGroups.current();
    const [first, ...next] = asking;
    if (first) setGrouping({ kind: "asking", group: into, asking: [first], next, size: joined + 1 });
  };

  /** The sessions of the row or column of the focused pane of tab `leader` (SSH-138). */
  const lineSessions = (leader: number, line: "row" | "column"): number[] => {
    const group = tabsRef.current.groups.get(leader);
    if (!group) return [];
    const ids = line === "row" ? rowOf(group.layout, group.focused) : columnOf(group.layout, group.focused);
    return ids.flatMap((id) => {
      const pane = tabsRef.current.tabs.find((candidate) => candidate.id === id);
      const session = pane ? sessionOf(pane) : null;
      return session === null ? [] : [session];
    });
  };
  /** A row or column joins the input group of its tab's panes, or a new one when none is in
   *  one; a server that asks first asks, as always. */
  const joinLine = (leader: number, line: "row" | "column") => {
    const sessions = lineSessions(leader, line);
    const target = sessionsOfTab(leader).map((session) => groupOf(groupsRef.current, session)).find((found) => found !== null) ?? null;
    void joinSessions(sessions, target?.group ?? null, false);
  };

  /** The tab menu's items for a grid (SSH-138): gathering every tab into it, spreading it into
   *  tabs, and its focused pane's row or column joining or leaving the input group. */
  const gridMenu = (leader: number): MenuItem[] => {
    const current = tabsRef.current;
    const split = current.groups.has(leader);
    const strip = stripTabs(current).length;
    const items: MenuItem[] = [
      { id: "gather", label: t("grid.gather"), disabled: strip < 2, onSelect: () => setTabs((now) => gathered(now, leader)) },
      { id: "spread", label: t("grid.spread"), disabled: !split, onSelect: () => setTabs((now) => spread(now, leader)) },
    ];
    if (!split) return items;
    const row = lineSessions(leader, "row");
    const column = lineSessions(leader, "column");
    const inGroup = (sessions: readonly number[]) => sessions.some((session) => groupOf(inputGroups, session) !== null);
    items.push(
      { id: "joinRow", label: t("grid.joinRow"), disabled: row.length === 0, onSelect: () => joinLine(leader, "row") },
      { id: "joinColumn", label: t("grid.joinColumn"), disabled: column.length === 0, onSelect: () => joinLine(leader, "column") },
      { id: "leaveRow", label: t("grid.leaveRow"), disabled: !inGroup(row), onSelect: () => leaveGroup(row) },
      { id: "leaveColumn", label: t("grid.leaveColumn"), disabled: !inGroup(column), onSelect: () => leaveGroup(column) },
    );
    return items;
  };

  /** Takes each of `sessions` out of its input group: one action (WORK-4). */
  const leaveGroup = (sessions: readonly number[]) => {
    for (const session of sessions) if (groupOf(groupsRef.current, session) !== null) void commands.leaveGroup(session);
  };

  /** The tab menu's items for input groups: a new group of all its panes, joining any group of
   *  any window it is not wholly in, and leaving. */
  const groupMenu = (leader: number): MenuItem[] => {
    const sessions = sessionsOfTab(leader);
    const items: MenuItem[] = [
      { id: "newGroup", label: t("groups.new"), disabled: sessions.length === 0, onSelect: () => void joinSessions(sessions, null, false) },
    ];
    for (const group of inputGroups) {
      if (sessions.length > 0 && sessions.every((session) => group.members.includes(session))) continue;
      items.push({
        id: `joinGroup:${group.group}`,
        label: t("groups.join", { group: String(group.group), count: String(group.members.length) }),
        disabled: sessions.length === 0,
        onSelect: () => void joinSessions(sessions, group.group, false),
      });
    }
    if (sessions.some((session) => groupOf(inputGroups, session) !== null)) {
      items.push({ id: "leaveGroup", label: t("groups.leave"), onSelect: () => leaveGroup(sessions) });
    }
    return items;
  };

  /** A folder's open (connected) sessions, in every window, in a new input group. */
  const groupFolder = (team: string | null, path: string) => {
    const open = [...statesRef.current].filter(([, state]) => sessionDot(state, false) === "connected").map(([session]) => session);
    void joinSessions(sessionsInFolder(sessionConnectionsRef.current, open, team, path), null, false);
  };

  const splitPane = (leader: number, direction: Direction) => {
    const current = tabsRef.current;
    const focused = focusedOf(current.groups, leader);
    const of = current.tabs.find((candidate) => candidate.id === focused);
    if (!of) return;
    if (isLocalShellTab(of)) {
      openLocalShell({ leader, direction });
      return;
    }
    if (of.container) {
      // A container's pane opens the same container again.
      const container = of.container;
      void containerSession(of, container).then((result) => {
        if (result.status !== "ok") return;
        const id = newTabId();
        setTabs((now) => splitTab(now, focused, direction, containerTab(of, container, result.data, id)));
      });
      return;
    }
    if (of.pod) {
      // A pod's pane opens the same pod again, in no group: a group is made by "Open all".
      const pod = of.pod;
      void commands.openPodSession(podKey(of), pod, OPENING_SIZE).then((result) => {
        if (result.status !== "ok") return;
        const id = newTabId();
        setTabs((now) => splitTab(now, focused, direction, podTab(of, pod, result.data, id)));
      });
      return;
    }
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
      case "containers":
        setContainersFor((open) => (open === focused ? null : focused));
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

  /** Asks to be told when the session of tab `id`'s focused pane finishes, or no longer
   *  (SSH-307). Only a connected one has something to finish. */
  const toggleTell = (id: number) => {
    const focused = focusedOf(tabsRef.current.groups, id);
    const tab = tabsRef.current.tabs.find((candidate) => candidate.id === focused);
    const session = tab ? sessionOf(tab) : null;
    if (session === null) return;
    const on = !isWatched(tellsRef.current, session);
    if (on && statesRef.current.get(session)?.state !== "connected") return;
    changeTells((now) => withWatch(now, session, on));
  };

  /** Moves panes to the window `to`, or a new one (`null`), their sessions kept (SSH-41): that
   *  window attaches its views, and these are dropped here without closing anything. A pane
   *  whose session is not open stays. */
  const moveToWindow = async (ids: readonly number[], to: string | null) => {
    const moving = tabsRef.current.tabs.filter((tab) => ids.includes(tab.id) && movedOf(tab) !== null);
    const moved = moving.flatMap((tab) => movedOf(tab, isWatched(tellsRef.current, sessionOf(tab) ?? -1)) ?? []);
    if (moved.length === 0) return;
    const result = to === null ? await commands.openWindow(moved) : await commands.moveTabs(to, moved);
    if (result.status !== "ok") return;
    setTabs((current) => moving.reduce((acc, tab) => closed(acc, tab.id), current));
    // Theirs to tell there from now on.
    changeTells((now) => without(now, moved.map(({ session }) => session)));
  };

  // What this window shows, for another to go on with if this page dies (SSH-417).
  const [tellShown] = useState(() => newestOnly((shown: MovedTab[]) => commands.windowShows(shown)));
  useEffect(() => {
    tellShown(tabs.tabs.flatMap((tab) => movedOf(tab, isWatched(tells, sessionOf(tab) ?? -1)) ?? []));
  }, [tabs, tells, tellShown]);

  /** Asked to close the window: its tabs close first, asking as the settings say. */
  const closeWindow = () => {
    const closing = tabsRef.current.tabs;
    const question = settingsRef.current?.closeQuestion ?? "liveSession";
    const { ask, live } = asksBeforeClosing(question, closing, statesRef.current);
    const first = closing[0];
    if (ask && first) {
      setConfirmClose({ ids: closing.map((tab) => tab.id), live, name: tabLabel(first, settingsRef.current?.remoteTitle ?? false), window: true });
    } else {
      void windowClosing().then(() => {
        closeNow(closing.map((tab) => tab.id));
        void commands.closeWindow();
      });
    }
  };
  const closeWindowRef = useRef(closeWindow);
  closeWindowRef.current = closeWindow;

  /** Connects a pane restored from the last run (SSH-46), as when it is opened. */
  const connectWaiting = (id: number) => {
    const tab = tabsRef.current.tabs.find((candidate) => candidate.id === id);
    if (!tab || tab.session.kind !== "waiting") return;
    setTabs((current) => withSession(current, id, { kind: "opening" }));
    startSession(id, tab.key);
  };

  // The workspace (SSH-46, WORK-6): this window's saved tabs come back at start, waiting to
  // connect unless the core says they connect; from then on its layout is saved as it changes.
  // Nothing is saved before the saved one was read, and nothing once the window is closing.
  const [restored, setRestored] = useState(false);
  const closingRef = useRef(false);
  useEffect(() => {
    const restore = async () => {
      await restoreWindow(
        moves,
        async () => {
          const result = await commands.restoreWorkspace();
          const saved = result.status === "ok" ? result.data : null;
          // The files panel's sizes the window had (SSH-266), for every tab it shows them in.
          if (saved) filesSizes.set(restoredSizes(saved.window));
          return saved;
        },
        newTabId,
        (back, saved) => {
          setTabs((current) => (current.tabs.length === 0 ? back : current));
          if (!saved.connect) return;
          for (const pane of waitingPanes(back)) {
            setTabs((current) => withSession(current, pane.id, { kind: "opening" }));
            startSession(pane.id, pane.key);
          }
        },
      );
      setRestored(true);
    };
    void restore();
  }, []);
  const files = useSyncExternalStore(filesSizes.subscribe, filesSizes.get);
  useEffect(() => {
    if (!restored || closingRef.current) return;
    const timer = setTimeout(() => {
      if (!closingRef.current) void commands.saveWindowLayout(savedOf(tabs, files));
    }, LAYOUT_SAVE_DELAY_MS);
    return () => clearTimeout(timer);
  }, [tabs, files, restored]);
  /** The window closes for good: the core keeps or drops its layout, before its tabs go. */
  const windowClosing = async () => {
    closingRef.current = true;
    await commands.windowClosing();
  };

  // This window's part of several (SSH-41): the tabs moved to it, the other windows a tab can
  // go to, and closing it once its tabs are closed. Each is asked for once its listener has
  // registered; the tabs that arrive are given once, so no answer of theirs is dropped.
  useEffect(() => {
    const take = async () => {
      const result = await commands.takeArrivingTabs();
      if (result.status !== "ok" || result.data.length === 0) return;
      setTabs((current) => result.data.reduce((acc, moved) => addedTab(acc, tabOfMoved(moved, newTabId())), current));
      changeTells((now) => result.data.reduce((acc, moved) => (moved.tellWhenDone ? withWatch(acc, moved.session, true) : acc), now));
    };
    const others = async () => {
      const result = await commands.otherWindows();
      return result.status === "ok" ? result.data : undefined;
    };
    const following = [
      onceListening((changed) => events.tabsArriving.listen(changed), () => void take()),
      followChanges((changed) => events.windowsChanged.listen(changed), others, setWindows),
    ];
    // From then on the core leaves closing this window to the page: said before the page hears
    // it, a click on Close would be lost.
    // Only this window's: a listener of any window hears the requests to close the others too.
    // A page that does not say it heard is taken for dead, and its window closed (SSH-414): said
    // last, so that one that fails here does not hold its window open.
    const closing = events.windowCloseRequested(getCurrentWebviewWindow()).listen(() => {
      closeWindowRef.current();
      void commands.closeRequestHeard();
    });
    void closing.then(() => commands.pageClosesWindow());
    return () => {
      for (const stop of following) stop();
      void closing.then((stop) => stop());
    };
  }, []);

  /** Runs a command of the palette or of its keys (SSH-47). One that needs a tab does nothing
   *  while there is none. */
  const runCommand = (id: CommandId) => {
    const active = tabsRef.current.active;
    if (needsTab(id) && active === null) return;
    switch (id) {
      case "command_palette":
        setPaletteOpen(true);
        return;
      case "servers_menu":
        setServersRequest((n) => n + 1);
        return;
      case "toggle_side_panel":
        setPanel(toggled);
        return;
      case "transfers_panel":
        setPanel((current) => pressed(current, "transfers"));
        return;
      case "forwards_panel":
        setPanel((current) => pressed(current, "forwards"));
        return;
      case "local_containers":
        if (localEngine) setPanel((current) => pressed(current, "containers"));
        return;
      case "kubernetes_panel":
        if (localKubectl) setPanel((current) => pressed(current, "kubernetes"));
        return;
      case "agents_panel":
        pressView("agents");
        return;
      case "full_screen":
        void commands.toggleFullScreen();
        return;
      case "open_settings":
        openSettings();
        return;
      case "new_connection":
        askSidebar("add");
        return;
      case "quick_connect":
        askSidebar("quick");
        return;
      case "filter_connections":
        askSidebar("filter");
        return;
      case "open_team_folder":
        askSidebar("openFolder");
        return;
      case "network_profiles":
        askSidebar("profiles");
        return;
      case "import_openssh":
        askImport("openssh");
        return;
      case "import_putty":
        askImport("putty");
        return;
      case "import_winsshterm":
        askImport("winsshterm");
        return;
      case "keys_page":
        openSettings("keys");
        return;
      case "known_hosts":
        openSettings("knownHosts");
        return;
      case "close_tab":
        if (active !== null) requestClose([active]);
        return;
      case "next_tab":
      case "previous_tab":
        setTabs((current) => cycled(current, id === "next_tab" ? 1 : -1));
        return;
      case "rename_tab":
        if (active !== null) setRenaming(active);
        return;
      case "duplicate_tab":
        if (active !== null) duplicateTab(active);
        return;
      case "reconnect_tab":
        if (active !== null) reconnectTab(active);
        return;
      case "tell_when_done":
        if (active !== null) toggleTell(active);
        return;
      case "split_right":
        paneAction({ kind: "split", direction: "row" });
        return;
      case "split_down":
        paneAction({ kind: "split", direction: "column" });
        return;
      case "close_pane":
        paneAction({ kind: "close" });
        return;
      case "zoom_pane":
        paneAction({ kind: "zoom" });
        return;
      case "tile_panes":
        if (active !== null) tilePanes(active);
        return;
      case "toggle_files":
        // As the tab's menu does: the focused pane's (SSH-53, SSH-389).
        if (active !== null) setTabs((current) => withFilesToggled(current, active));
        return;
      case "search_scrollback":
        if (active !== null) {
          const pane = focusedOf(tabsRef.current.groups, active);
          setSearchAsked((now) => ({ pane, times: now.times + 1 }));
        }
        return;
      case "containers":
        paneAction({ kind: "containers" });
        return;
      case "new_window":
        void commands.openWindow([]);
        return;
      case "move_to_new_window":
        // The focused pane (the tab, when it is not split), its session kept (SSH-41).
        if (active !== null) void moveToWindow([focusedOf(tabsRef.current.groups, active)], null);
        return;
      case "new_local_shell":
        openLocalShell(null);
        return;
      case "local_shell_beside":
        if (active !== null) openLocalShell({ leader: active, direction: "row" });
        return;
      case "group_tab":
        if (active !== null) void joinSessions(sessionsOfTab(active), null, false);
        return;
      case "leave_group":
        if (active !== null) leaveGroup(sessionsOfTab(active));
        return;
      case "next_region":
      case "previous_region":
        moveRegion(document, id === "next_region" ? 1 : -1, regionFocus.current);
        return;
      case "gather_tabs":
        if (active !== null) setTabs((now) => gathered(now, active));
        return;
      case "spread_panes":
        if (active !== null) setTabs((now) => spread(now, active));
        return;
      case "pods":
        if (active !== null) {
          const pane = focusedOf(tabsRef.current.groups, active);
          setPodsFor((open) => (open === pane ? null : pane));
        }
        return;
      case "command_bar":
        setCommandBarOpen((open) => !open);
        return;
      case "run_commands":
        setRunner({ folder: null });
        return;
      default: {
        const unknown: never = id;
        return unknown;
      }
    }
  };
  const runRef = useRef(runCommand);
  runRef.current = runCommand;
  // The keys in force: the settings' own over each command's default.
  const currentKeys = useMemo(() => bindings(settings?.shortcuts ?? {}), [settings]);
  const keysRef = useRef(currentKeys);
  keysRef.current = currentKeys;
  useEffect(() => setKeysInForce(currentKeys), [currentKeys]);
  // The snippets' keys: those no command, pane or earlier snippet has (SSH-73).
  const snippetKeys = useMemo(() => boundSnippets(snippets, currentKeys), [snippets, currentKeys]);
  const snippetKeysRef = useRef(snippetKeys);
  snippetKeysRef.current = snippetKeys;
  useEffect(() => setSnippetKeysInForce(snippetKeys.keys()), [snippetKeys]);
  /** The session of the pane in front, if it has one. */
  const frontSession = (): number | null => {
    const active = tabsRef.current.active;
    if (active === null) return null;
    const pane = focusedOf(tabsRef.current.groups, active);
    const tab = tabsRef.current.tabs.find((candidate) => candidate.id === pane);
    return tab ? sessionOf(tab) : null;
  };
  /** A snippet's button or keys: sent to the session in front at once when nothing stands in
   *  the way; else its dialog opens, saying why (a production server asks first, a local shell
   *  has no host). */
  const quickSend = (snippet: Snippet) => {
    const front = frontSession();
    if (front === null) {
      setSendingSnippet({ kind: "own", snippet });
      return;
    }
    void commands.sendSnippet([front], { kind: "own", line: snippet.line }, false).then((result) => {
      const sent = result.status === "ok" && result.data.kind === "line" && result.data.outcome.kind === "sent" && result.data.outcome.sent.length > 0;
      if (!sent) setSendingSnippet({ kind: "own", snippet });
    });
  };
  const quickSendRef = useRef(quickSend);
  quickSendRef.current = quickSend;
  const pinned = buttons(snippets);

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
  // What the tree marks as connected and its bottom line counts: the core's sessions (SSH-196).
  const connected = useMemo(() => connectedKeys(states, sessionConnections), [states, sessionConnections]);
  const openSessions = useMemo(() => openSessionCount(states), [states]);

  // The window's title follows the tab in front, by the settings' pattern (SSH-23).
  const title = windowTitle(settings?.windowTitle ?? "{name}", active, t("appName"));
  useEffect(() => {
    void commands.setWindowTitle(title);
  }, [title]);
  return (
    <div className="app" data-side-panel={panel.kind} data-sidebar-side={settings?.sidebar ?? "left"}>
      <TitleBar
        servers={menuNodes}
        serversRequest={serversRequest}
        onOpenServer={(connection) => void openAtHandRef.current(connection)}
        onSearch={() => setPaletteOpen(true)}
        onClose={() => closeWindowRef.current()}
      />
      <ActivityBar
        panel={panel}
        settingsOpen={settingsOpen !== null}
        activeTransfers={activeCount(transfers)}
        runningForwards={runningCount(forwards)}
        localEngine={localEngine}
        localKubectl={localKubectl}
        waitingProposals={proposals.length}
        onPress={pressView}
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
          said={treeSaid}
          onSaid={() => setTreeSaid(null)}
          request={sidebarRequest}
          onRequestTaken={() => setSidebarRequest(null)}
          connected={connected}
          openSessions={openSessions}
          onGroupFolder={groupFolder}
          onOpenMany={requestOpenMany}
          onRunInFolder={(team, path) => setRunner({ folder: { team, path } })}
          folderHasConnected={(team, path) => folderHasConnected(connected, team, path)}
          atHand={atHand}
          onOpenAtHand={(connection) => void openAtHand(connection)}
          onOpenCluster={openCluster}
        />
      )}
      {panel.kind === "transfers" && <TransfersPanel transfers={transfers} onHide={() => setPanel(HIDDEN)} />}
      {panel.kind === "forwards" && <ForwardsPanel forwards={forwards} tools={tools} onHide={() => setPanel(HIDDEN)} />}
      {panel.kind === "containers" && localEngine && (
        <ContainersPanel of={THIS_MACHINE_PANEL} onOpen={(container) => openLocalContainer(container)} onClose={() => setPanel(HIDDEN)} />
      )}
      {panel.kind === "kubernetes" && (localKubectl || kubeOf.kind === "cluster") && (
        <PodsPanel
          key={kubeOf.kind === "cluster" ? `cluster-${kubeOpened}` : "local"}
          of={kubeOf}
          onOpenPod={(pod) => openPod(hostOf(kubeOf), pod, "tab")}
          onOpenAll={(context, namespace, workload, agreed) => openWorkload(hostOf(kubeOf), context, namespace, workload, agreed)}
          onClose={() => setPanel(HIDDEN)}
        />
      )}
      {panel.kind === "agents" && <McpPage proposals={proposals} section={mcpSection} onSection={setMcpSection} />}
      {/* The MCP agents page stands in place of the workspace, which stays as it is behind it. */}
      <main className="main" aria-label={t("sessions.label")} hidden={panel.kind === "agents"}>
        {(() => {
          const offer = offered(update);
          return offer !== null && !noticeLater && installing === null ? (
            <UpdateNotice offer={offer} onUpdate={() => setInstalling(offer)} onLater={() => setNoticeLater(true)} />
          ) : null;
        })()}
        <TabStrip
          tabs={{ ...tabs, tabs: strip }}
          states={states}
          exchanges={exchanges}
          remoteTitles={remoteTitles}
          onActivate={(id) => setTabs((current) => ({ ...current, active: id }))}
          onClose={(id) => requestClose([id])}
          // The strip's other tabs: the panes of this one stay (SSH-389).
          onCloseOthers={(id) => requestClose(stripTabs(tabsRef.current).filter((tab) => tab.id !== id).map((tab) => tab.id))}
          onRename={setRenaming}
          onDuplicate={duplicateTab}
          onReconnect={reconnectTab}
          tells={tells}
          tellOfTab={(id) => tabTell(tells, sessionsOfTab(id))}
          onToggleTell={toggleTell}
          onLog={(id) => {
            const focused = focusedOf(tabsRef.current.groups, id);
            const tab = tabsRef.current.tabs.find((candidate) => candidate.id === focused);
            const session = tab ? sessionOf(tab) : null;
            if (session !== null) toggleLog(session);
          }}
          onSplit={splitPane}
          onLocalShellBeside={(leader) => openLocalShell({ leader, direction: "row" })}
          onTile={tilePanes}
          onContainers={(id) => setContainersFor(focusedOf(tabsRef.current.groups, id))}
          onPods={(id) => setPodsFor(focusedOf(tabsRef.current.groups, id))}
          splitTabs={new Set(tabs.groups.keys())}
          windows={windows}
          onMoveToWindow={(id, to) => void moveToWindow(panesOf(tabsRef.current.groups, id), to)}
          onToggleFiles={(id) => setTabs((current) => withFilesToggled(current, id))}
          onMove={(id, to) => setTabs((current) => moved(current, id, to))}
          groupMenu={groupMenu}
          gridMenu={gridMenu}
          groupOfTab={(id) => {
            for (const session of sessionsOfTab(id)) {
              const group = groupOf(inputGroups, session);
              if (group) return group.group;
            }
            return null;
          }}
        />
        {/* The snippets pinned as buttons, for the session in front (SSH-73, WORK-9). */}
        {active && pinned.length > 0 && (
          <div className="snippet-bar" role="toolbar" aria-label={t("snippets.bar")}>
            {pinned.map((snippet) => (
              <button
                key={snippet.id}
                type="button"
                className="button snippet-button"
                // One half out of the bar comes into it whole: the browser leaves it as it is.
                onFocus={(e) => e.currentTarget.scrollIntoView({ block: "nearest", inline: "nearest" })}
                title={snippet.keys ? `${snippet.line} (${keysText(snippet.keys, onMac())})` : snippet.line}
                onClick={() => quickSend(snippet)}
              >
                {snippet.name}
              </button>
            ))}
          </div>
        )}
        <div className="workspace">
          {strip.map(({ id }) => {
            const group = tabs.groups.get(id);
            const focused = group?.focused ?? id;
            const content = (paneId: number, shown: boolean) => {
              const pane = tabs.tabs.find((candidate) => candidate.id === paneId);
              const mark = pane ? groupMark(inputGroups, sessionOf(pane)) : null;
              return pane ? (
                // The pane the pointer goes down in takes the focus.
                <div
                  className="pane-body"
                  data-files={pane.session.kind === "noTerminal" || undefined}
                  data-environment={pane.environment?.tone}
                  data-environment-border={(pane.environment && settings?.environmentBorder) || undefined}
                  onPointerDownCapture={() => paneId !== focused && setTabs((now) => focusedPane(now, paneId))}
                >
                  {/* The input group's marker on every member (ADR-009). The server's environment
                      type is always written (SSH-131, CONN-3): in the status line of an open
                      session (SSH-268), here for a pane that has none. */}
                  {((pane.environment && pane.session.kind !== "open") || mark) && (
                    <div className="pane-header">
                      {pane.environment && pane.session.kind !== "open" && (
                        <span className={badgeClass(pane.environment)}>{environmentName(t, pane.environment.name)}</span>
                      )}
                      {mark && (
                        <span className="badge tone-blue group-mark" role="status">
                          <Icon name="inputGroup" />
                          <span>
                            {mark.notConnected > 0
                              ? t("groups.markNotConnected", { group: String(mark.group), count: String(mark.size), notConnected: String(mark.notConnected) })
                              : t("groups.mark", { group: String(mark.group), count: String(mark.size) })}
                          </span>
                        </span>
                      )}
                      {/* The one action that takes this member out of its group (WORK-4). */}
                      {mark && (
                        <button
                          type="button"
                          className="icon-button group-leave"
                          aria-label={t("groups.leaveNamed", { group: String(mark.group) })}
                          title={t("groups.leaveNamed", { group: String(mark.group) })}
                          onClick={() => leaveGroup([sessionOf(pane) ?? -1])}
                        >
                          <Icon name="close" />
                        </button>
                      )}
                    </div>
                  )}
                  <div className="pane-content">
                    <div className="pane-session">
                      <TabContent
                        tab={pane}
                        visible={id === tabs.active && shown && panel.kind !== "agents"}
                        focused={paneId === focused}
                        states={states}
                        legacy={legacy}
                        notices={notices}
                        exchanges={exchanges}
                        keyOffers={keyOffers}
                        figures={figures}
                        notSaved={notSaved}
                        onDismissNotSaved={dismissNotSaved}
                        logFailed={logFailed}
                        onDismissLogFailed={dismissLogFailed}
                        logs={logs}
                        logsOpen={logsOpen}
                        onToggleLog={toggleLog}
                        onLog={setLogOf}
                        settings={settings}
                        scheme={chooseScheme(schemes, tabSchemes.get(paneId) ?? null, settings?.scheme ?? SYSTEM_SCHEME)}
                        // Nothing is marked until its files are read: a rule they turn off never shows.
                        highlight={settings && tabHighlights.has(paneId) ? rulesInUse(settings.highlightRules, tabHighlights.get(paneId) ?? null) : []}
                        searchAsked={searchAsked.pane === paneId ? searchAsked.times : 0}
                        watching={isWatched(tells, sessionOf(pane) ?? -1)}
                        inView={inView.has(sessionOf(pane) ?? -1)}
                        onFinished={tell}
                        onTitle={(session, text) => setTabs((current) => withRemoteTitle(current, session, text))}
                        onSaveQuick={(target) => setSavingQuick({ tab: paneId, target })}
                        onKnownHosts={openKnownHosts}
                        onConnect={() => connectWaiting(paneId)}
                        onShowFiles={() => setTabs((current) => withFilesPanel(current, paneId, true))}
                        onHideFiles={() => setTabs((current) => withFilesPanel(current, paneId, false))}
                        onShowTransfers={() => setPanel(TRANSFERS)}
                        groupSize={mark?.size ?? null}
                      />
                    </div>
                    {containersFor === paneId && !pane.container && !pane.pod && (
                      <ContainersPanel
                        of={{ kind: "host", tab: pane }}
                        onOpen={(container, where) => openContainer(pane, container, where)}
                        onFiles={(container, where) => openContainerFiles(pane, container, where)}
                        onClose={() => setContainersFor(null)}
                      />
                    )}
                    {podsFor === paneId && !pane.container && !pane.pod && pane.quick === null && pane.protocol === "ssh" && (
                      <PodsPanel
                        of={{ kind: "host", tab: pane }}
                        onOpenPod={(pod, where) => openPod(pane, pod, where)}
                        onFiles={(pod, where) => openPodFiles(pane, pod, where)}
                        onOpenAll={(context, namespace, workload, agreed) => openWorkload(pane, context, namespace, workload, agreed)}
                        onClose={() => setPodsFor(null)}
                      />
                    )}
                  </div>
                </div>
              ) : null;
            };
            return (
              <div
                key={panelOf(tabs, id)}
                id={`tab-panel-${id}`}
                role="tabpanel"
                aria-labelledby={`tab-${id}`}
                className="tab-panel"
                hidden={id !== tabs.active}
              >
                <Panes
                  layout={group?.layout ?? { kind: "pane", id }}
                  zoomed={group?.zoomed ?? false}
                  focused={focused}
                  pane={content}
                  onSizes={(path, sizes) =>
                    setTabs((now) => withGroup(now, id, (g) => ({ ...g, layout: withSizes(g.layout, path, sizes) })))
                  }
                />
              </div>
            );
          })}
          {!active && <WelcomeScreen onCommand={runCommand} />}
        </div>
        {commandBarOpen && (
          <CommandBar
            sessions={[...states].map(([session, state]) => `${session}:${state.state}`).join(",")}
            onClose={() => setCommandBarOpen(false)}
          />
        )}
      </main>
      <Prompts />
      <Approvals />
      {sendingSnippet && (
        <SnippetDialog
          offered={sendingSnippet}
          front={frontSession()}
          sessions={[...states].map(([session, state]) => `${session}:${state.state}`).join(",")}
          onClose={() => setSendingSnippet(null)}
        />
      )}
      {runner && <RunnerDialog folder={runner.folder} snippets={snippets} onClose={() => setRunner(null)} />}
      {paletteOpen && (
        <CommandPalette
          snippets={offeredAll(snippets, teamSnippets)}
          onSnippet={(snippet) => {
            setPaletteOpen(false);
            requestAnimationFrame(() => setSendingSnippet(snippet));
          }}
          hasTab={tabs.active !== null}
          hidden={[...(localEngine ? [] : (["local_containers"] as const)), ...(localKubectl ? [] : (["kubernetes_panel"] as const))]}
          atHand={atHand}
          onCancel={() => setPaletteOpen(false)}
          onOpenServer={(connection) => {
            setPaletteOpen(false);
            requestAnimationFrame(() => void openAtHandRef.current(connection));
          }}
          onRun={(id) => {
            setPaletteOpen(false);
            // After the palette has closed, so what the command opens takes the focus.
            requestAnimationFrame(() => runRef.current(id));
          }}
          onTool={(key, tool) => {
            setPaletteOpen(false);
            startToolOf(key, tool);
          }}
        />
      )}
      {reviewing && (
        <ReviewChanges
          root={reviewing.root}
          name={reviewing.name}
          onClose={(accepted) => {
            setReviewing(null);
            if (accepted) reviewing.then();
          }}
        />
      )}
      {askingCluster && (
        <MissingValues
          of={{ kind: "cluster", key: askingCluster.cluster.key }}
          name={askingCluster.cluster.listing.kind === "cluster" ? askingCluster.cluster.listing.name : askingCluster.cluster.key.id}
          missing={{ variables: [...askingCluster.names], secrets: [] }}
          onCancel={() => setAskingCluster(null)}
          onSaved={() => {
            const { cluster } = askingCluster;
            setAskingCluster(null);
            void openCluster(cluster);
          }}
        />
      )}
      {asking && (
        <MissingValues
          of={{ kind: "connection", key: asking.connection.key }}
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
          onCleared={(cleared) => {
            const said = clearedHere(cleared, "server").map((line) => sayText(t, line));
            if (said.length > 0) setTreeSaid({ tone: clearedTone(cleared), text: said.join(" ") });
          }}
          onPasswordsLeft={(entries) => setTreeSaid({ tone: "failure", text: t("left.unusedPasswords", { entries: entries.join(", ") }) })}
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
            problem={settingsProblem === null ? null : problemText(t, settingsProblem)}
            category={settingsOpen}
            onCategory={openSettings}
            onClose={() => setSettingsOpen(null)}
            knownHostsQuery={knownHostsQuery}
            update={update}
            onCheckUpdate={() => void checkForUpdate()}
            onInstallUpdate={(offer) => {
              setSettingsOpen(null);
              setInstalling(offer);
            }}
            schemes={schemes}
            onSchemeDraft={(id, colors) =>
              setSchemes((current) => current.map((scheme) => (scheme.id === id ? { ...scheme, colors } : scheme)))
            }
            onSchemesChanged={reloadSchemes}
            onSnippetsChanged={reloadSnippets}
          />
        ) : (
          <SettingsUnavailable onClose={() => setSettingsOpen(null)} />
        ))}
      {installing && <UpdateDialog offer={installing} xServerStart={settings?.xServerStart ?? null} onClose={() => setInstalling(null)} />}
      {confirmClose && (
        <CloseSessions
          live={confirmClose.live}
          name={confirmClose.name}
          onCancel={() => setConfirmClose(null)}
          onClose={() => {
            const { ids, window } = confirmClose;
            setConfirmClose(null);
            if (window) {
              void windowClosing().then(() => {
                closeNow(ids);
                void commands.closeWindow();
              });
            } else {
              closeNow(ids);
            }
          }}
        />
      )}
      {grouping.kind === "asking" && (
        <GroupQuestion
          names={grouping.asking.map((asked) => asked.name)}
          size={grouping.size}
          onCancel={() => void answerJoin(false)}
          onJoin={() => void answerJoin(true)}
        />
      )}
      {openingMany !== null && (
        <OpenManyQuestion
          asked={openingMany}
          onCancel={() => setOpeningMany(null)}
          onOpen={() => {
            const asked = openingMany;
            setOpeningMany(null);
            void openMany(asked);
          }}
        />
      )}
      {grouping.kind === "failed" && (
        <Dialog title={t("groups.failedTitle")} size="sm" onCancel={() => setGrouping({ kind: "none" })}>
          <p className="dialog-text">{grouping.text}</p>
          <div className="dialog-actions">
            <button type="button" className="button button-primary" onClick={() => setGrouping({ kind: "none" })}>
              {t("groups.close")}
            </button>
          </div>
        </Dialog>
      )}
      {renaming !== null && (
        <RenameTab
          initial={strip.find((tab) => tab.id === renaming)?.customName ?? ""}
          placeholder={strip.find((tab) => tab.id === renaming)?.name ?? ""}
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

/** What joining an input group needs from the person: nothing, a yes for the servers that ask
 *  first (named, with the group's size once they join), or to read why it failed. */
type Grouping =
  | { readonly kind: "none" }
  | {
      readonly kind: "asking";
      readonly group: number | null;
      readonly asking: readonly { readonly session: number; readonly name: string }[];
      /** Servers that ask their own question after this one, in turn (SSH-138). */
      readonly next: readonly { readonly session: number; readonly name: string }[];
      readonly size: number;
    }
  | { readonly kind: "failed"; readonly text: string };

/** "Join the input group?" before a server that asks first (a production one) joins: it names
 *  each, and says how many sessions what is typed will reach. Cancel has the focus. */
function GroupQuestion({ names, size, onCancel, onJoin }: { names: readonly string[]; size: number; onCancel: () => void; onJoin: () => void }) {
  const { t } = useTranslation("shell");
  return (
    <Dialog title={t("groups.askTitle")} size="sm" onCancel={onCancel}>
      <p className="dialog-text">{t("groups.askBody", { names: names.join(", "), count: String(size) })}</p>
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-danger" onClick={onJoin}>
          {t("groups.askJoin")}
        </button>
      </div>
    </Dialog>
  );
}

/** "Open N servers?" above the number the settings say (SSH-138): how they open, and the list
 *  of every one. Cancel has the focus. */
function OpenManyQuestion({ asked, onCancel, onOpen }: { asked: OpenMany; onCancel: () => void; onOpen: () => void }) {
  const { t } = useTranslation("shell");
  const count = String(asked.servers.length);
  const as = asked.as === "tabs" ? t("openMany.asTabs") : asked.group ? t("openMany.asGroup") : t("openMany.asGrid");
  return (
    <Dialog title={t("openMany.askTitle", { count })} size="sm" onCancel={onCancel}>
      <p className="dialog-text">{t("openMany.askBody", { as })}</p>
      <ul className="open-many-list">
        {asked.servers.map((connection) => (
          <li key={keyText(connection.key)}>{displayName(connection)}</li>
        ))}
      </ul>
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-primary" onClick={onOpen}>
          {t("openMany.open", { count })}
        </button>
      </div>
    </Dialog>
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
  notices,
  exchanges,
  keyOffers,
  figures,
  notSaved,
  onDismissNotSaved,
  logFailed,
  onDismissLogFailed,
  logs,
  logsOpen,
  onToggleLog,
  onLog,
  settings,
  scheme,
  highlight,
  searchAsked,
  watching,
  inView,
  onFinished,
  onTitle,
  onSaveQuick,
  onKnownHosts,
  onConnect,
  onShowFiles,
  onHideFiles,
  onShowTransfers,
  groupSize,
}: {
  tab: Tab;
  visible: boolean;
  /** It is its tab's focused pane: its terminal takes the keys. */
  focused: boolean;
  states: ReadonlyMap<number, SessionStateItem>;
  legacy: ReadonlyMap<number, readonly string[]>;
  /** What each session's options did (SSH-71). */
  notices: ReadonlyMap<number, readonly SessionNoticeItem[]>;
  /** The key exchange each hop of each session agreed (AUTH-10). */
  exchanges: ReadonlyMap<number, Agreed>;
  /** The post-quantum host keys each session offers (ADR-029). */
  keyOffers: ReadonlyMap<number, readonly HostKeyOfferItem[]>;
  figures: ReadonlyMap<number, ServerFiguresItem>;
  /** Why the keychain did not keep the password a session's person asked to remember. */
  notSaved: ReadonlyMap<number, string>;
  onDismissNotSaved: (session: number) => void;
  /** Why a session's log could not be written (SSH-50). */
  logFailed: ReadonlyMap<number, string>;
  onDismissLogFailed: (session: number) => void;
  logs: ReadonlyMap<number, readonly string[]>;
  logsOpen: ReadonlySet<number>;
  onToggleLog: (session: number) => void;
  onLog: (session: number, lines: readonly string[]) => void;
  settings: Settings | null;
  /** Its color scheme, and the name its files gave that the person does not have. */
  scheme: SchemeChoice;
  /** The highlighting rules it uses (TERM-14). */
  highlight: readonly HighlightRuleItem[];
  /** Its terminal's count of searches the palette asked for (SSH-49). */
  searchAsked: number;
  /** The person asked to be told when its session finishes (SSH-307). */
  watching: boolean;
  /** The person has it in front of them: shown, in the window in front. */
  inView: boolean;
  onFinished: (session: number, how: Finish) => void;
  /** The program of session `session` set its terminal's title. */
  onTitle: (session: number, title: string) => void;
  /** Saves the tab's quick connection, in the connection editor. */
  onSaveQuick: (target: QuickItem) => void;
  /** Opens the known hosts page searching for `host`. */
  onKnownHosts: (host: string) => void;
  /** Connects a pane restored from the last run. */
  onConnect: () => void;
  /** Shows the files panel beside its terminal (SSH-58). */
  onShowFiles: () => void;
  /** Hides it, from the panel's own close (SSH-277). */
  onHideFiles: () => void;
  /** Shows the transfers panel (SSH-150: files dropped on the terminal were queued). */
  onShowTransfers: () => void;
  /** How many sessions its input group has, when it is in one (ADR-009): a paste of several
   *  lines says so. */
  groupSize: number | null;
}) {
  const { t } = useTranslation("shell");
  const session = tab.session;
  switch (session.kind) {
    case "waiting":
      return (
        <div className="session-waiting">
          <p className="session-status">{t("session.waiting")}</p>
          <button type="button" className="button button-primary" autoFocus={visible && focused} onClick={onConnect}>
            {t("session.connect")}
          </button>
        </div>
      );
    case "opening":
      return <p className="session-status">{t("session.opening")}</p>;
    case "noTerminal":
      return <FileExplorer connection={tab.key} name={tab.name} inside={filesInside(tab)} />;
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
      const said = (notices.get(session.session) ?? []).map(noticeText);
      const unlogged = logFailed.get(session.session) ?? null;
      // What the session agreed (AUTH-10): a padlock beside its status. Closed and green with a
      // post-quantum key exchange, closed and amber with an exclamation mark without one, open
      // and red on a legacy algorithm; pointed at, it says what that means and each hop's key
      // exchange, host key and login, each post-quantum or not (ADR-029).
      const exchange = exchangeIndicator(t, exchanges.get(session.session) ?? NOTHING_AGREED, weak);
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
          {/* What the session's options did (SSH-71): a forwarded agent warns while it lasts. */}
          {said.map((notice) => (
            <p key={notice.key} className="session-banner" role="status">
              <Icon name={notice.warning ? "unencrypted" : "error"} />
              <span>{t(notice.key, { ...notice.values })}</span>
            </p>
          ))}
          <HostKeyOffers session={session.session} offers={keyOffers.get(session.session) ?? []} />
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
          {unlogged !== null && (
            <div className="session-banner session-notice" role="status">
              <Icon name="error" />
              <span>{t("session.logFailed", { detail: unlogged })}</span>
              <button
                type="button"
                className="icon-button"
                aria-label={t("session.dismiss")}
                title={t("session.dismiss")}
                onClick={() => onDismissLogFailed(session.session)}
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
            <TerminalWithFiles
              session={session.session}
              colors={scheme.scheme ? terminalColors(scheme.scheme.colors) : null}
              highlight={highlight}
              visible={visible}
              focused={focused}
              settings={settings}
              label={tab.name}
              guardedType={tab.guardedType}
              groupSize={groupSize}
              tint={settings.environmentTint ? (tab.environment?.tone ?? null) : null}
              searchAsked={searchAsked}
              watching={watching}
              inView={inView}
              onFinished={(how) => onFinished(session.session, how)}
              onTitle={(title) => onTitle(session.session, title)}
              files={hasFiles(tab) ? { connection: tab.key, name: tab.name, inside: filesInside(tab), shown: tab.filesPanel, onShow: onShowFiles, onHide: onHideFiles } : null}
              onShowTransfers={onShowTransfers}
            />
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
            <div className={isTrouble(state) ? "session-status session-trouble" : "session-status"}>
              <p className="session-said" role="status">
                {/* Which connection this pane is (SSH-264), after its environment type (SSH-268,
                    CONN-3): on the left, the name cut first when short, then the type. */}
                <span className="session-who" data-badge={tab.environment ? true : undefined}>
                  {tab.environment && (
                    <span className={`${badgeClass(tab.environment)} session-badge`} title={environmentName(t, tab.environment.name)}>
                      {environmentName(t, tab.environment.name)}
                    </span>
                  )}
                  <span className="session-name" title={tab.name}>
                    {tab.name}
                  </span>
                </span>
                <span className="session-state">
                  {isTrouble(state) && <Icon name="error" />}
                  <span>{sayText(t, text)}</span>
                  {exchange !== null && !isTrouble(state) && (
                    <span
                      className="session-exchange"
                      role="img"
                      data-tone={exchange.tone}
                      aria-label={exchange.label}
                      title={exchange.detail}
                    >
                      <Icon name={PADLOCKS[exchange.tone]} />
                    </span>
                  )}
                </span>
              </p>
              <ServerFigures shown={figures.get(session.session)} />
            </div>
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
