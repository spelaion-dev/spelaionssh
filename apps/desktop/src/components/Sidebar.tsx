import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type AtHand, isPinned } from "../atHand";
import { IMPORT_SOURCES, sourceKey } from "../importFrom";
import { problemText } from "../problems";
import { invalidClusterText } from "../invalid";
import { idProblemSaid } from "../reasons";
import { clearedAtPaths, clearedHere } from "../left";
import { clearedTone, type Notice, notFollowedTone } from "../notice";
import { showsFigures } from "../serverFigures";
import { sayText, type StateText } from "../sessionState";
import type {
  ClearedItem,
  ConnectionKeyItem_Serialize,
  EnvironmentItem,
  FiguresTargetItem,
  FolderMovedItem_Serialize,
  ImportSourceItem,
  TreeFolderItem_Serialize,
} from "../bindings";
import { commands, events } from "../bindings";
import {
  type Connection,
  type ConnectionKey,
  displayName,
  EMPTY_FORM,
  type Form,
  formOf,
  keyText,
  movedSelection,
  type Section,
  sectionsSaid,
} from "../connections";
import { countedKey } from "../counted";
import { badgeClass, environmentName } from "../environment";
import { errorText } from "../errorText";
import { inOrder, onceListening } from "../follow";
import { openable, type OpenAs, serversUnder } from "../openMany";
import { type Chosen, type Choosing, chose, chosenServers, menuOfChosen, NOTHING_CHOSEN, showsSelected } from "../chosen";
import { platformOf } from "../paste";
import { openerOf, setupText, toolName, toolsOf } from "../tools";
import { shownKeys } from "../keymap";
import { LIST_KEYS } from "../shortcuts";
import { canWrite, savePlaces, teamNeed } from "../teams";
import {
  buildTree,
  type Cluster,
  clusterName,
  expandedAfterMove,
  type Folder,
  folderKey,
  folderOf,
  isSelected,
  keysToReveal,
  moveTargetsAcross,
  parentIndex,
  parseFilter,
  type Row,
  rowFolder,
  type Selection,
  selectionOf,
  serverCount,
  type Team,
  type Tree,
  visibleRows,
} from "../tree";
import { AtHandList } from "./AtHand";
import { ClusterDialog, type ClusterDialogMode } from "./ClusterDialog";
import { ConnectionDialog } from "./ConnectionDialog";
import { DeleteConnection } from "./DeleteConnection";
import { DeleteFolder } from "./DeleteFolder";
import { EmptyState } from "./EmptyState";
import { NewFolder, RenameFolder } from "./FolderName";
import { Icon } from "./Icons";
import { ImportFrom } from "./ImportFrom";
import { Menu, type MenuItem } from "./Menu";
import { MoveConnection, MoveFolder } from "./MoveConnection";
import { ProfilesDialog } from "./ProfilesDialog";
import { OpenTeamFolder } from "./OpenTeamFolder";
import { ReviewChanges } from "./ReviewChanges";

type TreeState =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly tree: Tree; readonly count: number }
  | { readonly kind: "failed"; readonly message: string };

type DialogState =
  | { readonly kind: "none" }
  | { readonly kind: "add" }
  | { readonly kind: "edit"; readonly key: ConnectionKey; readonly form: Form; readonly said: ReadonlySet<Section> }
  | { readonly kind: "view"; readonly key: ConnectionKey; readonly form: Form; readonly said: ReadonlySet<Section> }
  | { readonly kind: "profiles" }
  | { readonly kind: "delete"; readonly connection: Connection }
  | { readonly kind: "move"; readonly connection: Connection }
  | { readonly kind: "newFolder"; readonly parent: Folder }
  | { readonly kind: "folderDefaults"; readonly folder: Folder; readonly form: Form; readonly said: ReadonlySet<Section> }
  | { readonly kind: "renameFolder"; readonly folder: Folder }
  | { readonly kind: "moveFolder"; readonly folder: Folder }
  | { readonly kind: "deleteFolder"; readonly folder: Folder }
  | { readonly kind: "openFolder" }
  | { readonly kind: "import"; readonly source: ImportSourceItem }
  | { readonly kind: "review"; readonly team: Team }
  | { readonly kind: "cluster"; readonly mode: ClusterDialogMode };

type MenuState = { readonly row: Row; readonly x: number; readonly y: number };

/** A dialog of this panel a command of the palette asked for (SSH-47); `n` makes each ask a new
 *  one. */
export type SidebarRequest =
  | { readonly kind: "add" | "openFolder" | "profiles" | "quick" | "filter"; readonly n: number }
  /** One of the imports from another program (CONN-7). */
  | { readonly kind: "import"; readonly source: ImportSourceItem; readonly n: number }
  /** The palette opens a server in one of its tools (SSH-128): here, so a refusal is said. */
  | { readonly kind: "tool"; readonly key: ConnectionKeyItem_Serialize; readonly tool: string; readonly n: number };

/** A server being dragged: where it was taken from and, once it moved far enough, the folder
 *  under the pointer (`""` for the top). */
type Drag = {
  readonly connection: Connection;
  readonly x: number;
  readonly y: number;
  readonly moving: boolean;
  readonly target: string | null;
};

/** A new server's editor opens on what it needs: its name and host, and how it logs in. */
const NEW_SERVER_SECTIONS: ReadonlySet<Section> = new Set(["general", "authentication"]);

/** How far the pointer moves before a press becomes a drag, in CSS pixels. */
const DRAG_DISTANCE = 4;

/** The side panel's connections as a tree (SSH-35, CONN-2, CONN-3, CONN-4, CONN-6): the
 *  directories of `servers/` as folders that open and close, a filter, each server's
 *  environment type as a badge, a context menu, and moving a server by dragging it onto a
 *  folder or with "Move to…". A folder is created, renamed, moved, copied, deleted and its
 *  defaults edited from its menu. The configuration reads, writes and moves every file.
 *  Each open team folder is a group below the personal connections (SSH-84, TEAM-1, TEAM-6):
 *  it says when it is not trusted or has changes to review, with the action that does it, and
 *  the tree is read again whenever a file changes on disk. */
export function Sidebar({
  onHide,
  onOpen,
  onOpenFiles,
  activeKey,
  followActiveTab,
  onQuick,
  reloadTo,
  said,
  onSaid,
  request,
  onRequestTaken,
  connected,
  openSessions,
  onGroupFolder,
  onRunInFolder,
  folderHasConnected,
  onOpenMany,
  atHand,
  onOpenAtHand,
  onOpenCluster,
}: {
  onHide: () => void;
  onOpen: (connection: Connection) => void;
  /** Opens the server's files on their own, in a tab with no terminal (SSH-53). */
  onOpenFiles: (connection: Connection) => void;
  /** The server of the tab in front, if the tab is a connection's. */
  activeKey: ConnectionKey | null;
  followActiveTab: boolean;
  /** Opens a quick connection (CONN-5): `null`, or why what was typed is not one. */
  onQuick: (text: string, legacy: boolean) => Promise<string | null>;
  /** A connection saved elsewhere (a quick connection's tab): the tree reloads and selects it. */
  reloadTo: { readonly key: ConnectionKey; readonly n: number } | null;
  /** What saving it has to say, which the panel shows once and then takes away (`onSaid`). */
  said: Notice | null;
  onSaid: () => void;
  /** A dialog a command asked for: New connection, Open a team folder, Network profiles, or the
   *  quick connect field. */
  request?: SidebarRequest | null;
  /** The panel took `request`: the app forgets it, so the panel mounting again (another panel
   *  shown, then this one) does not run it a second time. */
  onRequestTaken: () => void;
  /** The connections with a connected session (`keyText` of each), as the core says them: each
   *  shows a dot on its icon (SSH-196). */
  connected: ReadonlySet<string>;
  /** How many sessions are open, for the line at the bottom of the panel. */
  openSessions: number;
  /** Puts the open sessions of the folder `path` of the layer `team` (`null`: personal), in
   *  every window, in a new input group (SSH-43). */
  onGroupFolder: (team: string | null, path: string) => void;
  /** Opens the command runner with the servers of that folder ticked (SSH-139). */
  onRunInFolder: (team: string | null, path: string) => void;
  /** Whether that folder has a connected session to put in a group. */
  folderHasConnected: (team: string | null, path: string) => boolean;
  /** Opens several servers at once (SSH-138): a folder's, or what the filter shows; as tabs or
   *  as a grid, and in one input group when `group` says so. */
  onOpenMany: (servers: readonly Connection[], as: OpenAs, group: boolean) => void;
  /** The pinned and recent servers, shown above the tree (SSH-137). */
  atHand: AtHand;
  /** Opens one of them: a team folder's server with changes to review shows the review first. */
  onOpenAtHand: (connection: Connection) => void;
  /** Opens a cluster entry in the Kubernetes browser (SSH-199): a change to review, or a value
   *  to give, is asked first. Says why it did not open, or `null`. */
  onOpenCluster: (cluster: Cluster) => Promise<string | null>;
}) {
  const { t, i18n } = useTranslation("shell");
  const [state, setState] = useState<TreeState>({ kind: "loading" });
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const [filter, setFilter] = useState("");
  const [selection, setSelection] = useState<Selection | null>(null);
  // What a change just made or moved: selected, and with no row until the tree is read again.
  const [awaited, setAwaited] = useState<Selection | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [dialog, setDialog] = useState<DialogState>({ kind: "none" });
  // Quick connect (CONN-5) is one of the ways to add in New connection's arrow: its field shows
  // when it is chosen there or from the palette, and goes once it opens a session or is left.
  const [quickShown, setQuickShown] = useState(false);
  const [quickFocus, setQuickFocus] = useState(0);
  const quickRef = useRef<HTMLInputElement>(null);
  const filterRef = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (quickFocus > 0) quickRef.current?.focus();
  }, [quickFocus]);
  // The menu of New connection's arrow: the other ways to add one.
  const [addMenu, setAddMenu] = useState<{ readonly x: number; readonly y: number } | null>(null);
  /** The menu that opens every server the filter shows (SSH-138). */
  const [shownMenu, setShownMenu] = useState<{ readonly x: number; readonly y: number } | null>(null);
  /** The servers chosen beyond the row in focus (SSH-230), and the menu that opens them. */
  const [chosen, setChosen] = useState<Chosen>(NOTHING_CHOSEN);
  const [chosenMenu, setChosenMenu] = useState<{ readonly x: number; readonly y: number } | null>(null);
  // A command of the palette opens one of this panel's dialogs, or the quick connect field.
  useEffect(() => {
    if (!request) return;
    onRequestTaken();
    switch (request.kind) {
      case "add":
        setDialog({ kind: "add" });
        return;
      case "openFolder":
        setDialog({ kind: "openFolder" });
        return;
      case "profiles":
        setDialog({ kind: "profiles" });
        return;
      case "import":
        setDialog({ kind: "import", source: request.source });
        return;
      case "quick":
        setQuickShown(true);
        setQuickFocus((n) => n + 1);
        return;
      case "filter":
        filterRef.current?.focus();
        filterRef.current?.select();
        return;
      case "tool":
        setSelection({ kind: "server", key: request.key });
        void startTool(request.key, request.tool);
        return;
      default: {
        const unknown: never = request;
        return unknown;
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- each request runs once, when it comes
  }, [request]);
  const [notice, setNotice] = useState<Notice | null>(null);
  const inform = (text: string) => setNotice({ tone: "info", text });
  const fail = (text: string) => setNotice({ tone: "failure", text });
  const [drag, setDrag] = useState<Drag | null>(null);
  const treeRef = useRef<HTMLUListElement>(null);
  const hide = t("sidePanel.hide");
  const add = t("connections.new");
  const openFolder = t("teams.openAction");
  const moreWays = t("connections.moreWays");
  const filterKeys = shownKeys("filter_connections");
  const filterLabel = t("tree.filter");

  const reveal = useCallback((key: ConnectionKey) => {
    setExpanded((current) => new Set([...current, ...keysToReveal(key)]));
    setSelection({ kind: "server", key });
  }, []);

  // The connections added from an agent's proposal (ADR-035 §8), `keyText` of each: a small
  // mark on their rows until the person clears it in the editor.
  const [marked, setMarked] = useState<ReadonlySet<string>>(new Set());
  // The marks and the tree are read from many places, and reads can overlap: an older answer that
  // arrives last changes nothing.
  const [marksAsked] = useState(inOrder);
  const [treeAsked] = useState(inOrder);
  const readMarks = useCallback(async () => {
    const newest = marksAsked();
    const result = await commands.proposalMarks();
    if (result.status === "ok" && newest()) setMarked(new Set(result.data.map((mark) => keyText(mark.key))));
  }, [marksAsked]);
  useEffect(() => onceListening((changed) => events.proposalsChanged.listen(changed), () => void readMarks()), [readMarks]);

  const reload = useCallback(async () => {
    void readMarks();
    const newest = treeAsked();
    const result = await commands.listConnections();
    if (!newest()) return;
    if (result.status === "ok") {
      setState({ kind: "loaded", tree: buildTree(result.data, i18n.language, (name) => environmentName(t, name)), count: result.data.connections.length });
    } else {
      setState({ kind: "failed", message: errorText(t, "list", result.error) });
    }
  }, [i18n.language, t, readMarks, treeAsked]);
  /** Reads the tree again after a change, with `what` it made or moved selected and the folders
   *  of `open` open. It is selected now, not once the tree is read (SSH-372): a row the person
   *  selects meanwhile stays, and the focus a dialog gives back does not take the first row in
   *  its place (`awaited`). */
  const showChanged = useCallback(
    async (what: Selection, open: (now: ReadonlySet<string>) => Set<string>) => {
      setSelection(what);
      setAwaited(what);
      await reload();
      setExpanded(open);
      setAwaited((now) => (now === what ? null : now));
    },
    [reload],
  );
  const showServer = useCallback(
    (key: ConnectionKey) => showChanged({ kind: "server", key }, (now) => new Set([...now, ...keysToReveal(key)])),
    [showChanged],
  );
  // Read once this panel listens, and when a file changed on disk (a pull, a share, another
  // window): the tree and its team folders' state are read again, without a restart.
  useEffect(() => onceListening((changed) => events.connectionsChanged.listen(changed), () => void reload()), [reload]);

  useEffect(() => {
    if (reloadTo) void showServer(reloadTo.key);
  }, [reloadTo, showServer]);
  useEffect(() => {
    if (said === null) return;
    setNotice(said);
    onSaid();
  }, [said, onSaid]);

  // Quick connect (CONN-5): what is typed, and why it was not opened.
  const [quick, setQuick] = useState("");
  const [quickProblem, setQuickProblem] = useState<string | null>(null);
  const [quickOpening, setQuickOpening] = useState(false);
  // The legacy algorithms for this quick connection alone (ADR-019): the person's tick, never
  // what was typed; it goes back off once a session opens.
  const [quickLegacy, setQuickLegacy] = useState(false);
  const submitQuick = async () => {
    if (quickOpening || quick.trim() === "") return;
    setQuickOpening(true);
    const problem = await onQuick(quick, quickLegacy);
    setQuickOpening(false);
    setQuickProblem(problem);
    if (problem === null) {
      setQuick("");
      setQuickLegacy(false);
      setQuickShown(false);
    }
  };

  // The tree follows the tab in front, when the settings say so.
  useEffect(() => {
    if (followActiveTab && activeKey) reveal(activeKey);
  }, [followActiveTab, activeKey, reveal]);

  const tree = state.kind === "loaded" ? state.tree : null;
  const terms = useMemo(() => parseFilter(filter), [filter]);
  const rows = useMemo(() => (tree ? visibleRows(tree, expanded, terms) : []), [tree, expanded, terms]);
  const index = rows.findIndex((row) => isSelected(row, selection));
  const current = index >= 0 ? rows[index] : undefined;
  const selectedServer = current?.kind === "server" ? current.connection : undefined;
  const currentId = current ? rowId(current) : null;
  /** Moves the focus to the row `target`, choosing as `how` says (SSH-230). */
  const goTo = (target: number, how: Choosing) => {
    const row = rows[target];
    if (!row) return;
    setChosen(chose(chosen, rows, index, target, how));
    setSelection(selectionOf(row));
  };

  useEffect(() => {
    if (currentId) document.getElementById(currentId)?.scrollIntoView({ block: "nearest" });
  }, [currentId]);

  /** Opens or closes a folder or a team's group, by its `folderKey`. */
  const toggle = (key: string, open?: boolean) =>
    setExpanded((now) => {
      const next = new Set(now);
      if (open ?? !next.has(key)) next.add(key);
      else next.delete(key);
      return next;
    });
  const toggleRow = (row: Row, open?: boolean) => {
    const folder = rowFolder(row);
    if (folder) toggle(folderKey(folder.team, folder.path), open);
  };

  /** Says each of `texts`, of what was removed (`cleared`); nothing when there is none. */
  const say = (texts: readonly StateText[], cleared: readonly ClearedItem[]) =>
    setNotice(texts.length > 0 ? { tone: clearedTone(cleared), text: texts.map((text) => sayText(t, text)).join(" ") } : null);
  const trust = async (team: Team) => {
    setNotice(null);
    const result = await commands.trustTeamFolder(team.item.root);
    if (result.status === "ok") {
      say(clearedAtPaths(result.data), result.data);
      await reload();
    } else fail(errorText(t, "trust", result.error));
  };
  const setReadOnly = async (team: Team, readOnly: boolean) => {
    setNotice(null);
    const result = await commands.setTeamFolderReadOnly(team.item.root, readOnly);
    if (result.status === "ok") await reload();
    else fail(errorText(t, "readOnly", result.error));
  };
  const view = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.connectionFields(connection.key);
    if (result.status === "ok") {
      setDialog({ kind: "view", key: connection.key, form: formOf(result.data), said: sectionsSaid(result.data) });
    } else {
      fail(errorText(t, "read", result.error));
    }
  };
  /** The team folder of a connection, `null` for a personal one. */
  const teamOf = (connection: Connection): Team | null =>
    connection.key.folder === null ? null : (tree?.teams.find((team) => team.item.root === connection.key.folder) ?? null);
  /** Whether a cluster entry's file may be changed from here, as a connection's: a personal
   *  one, or one of a team folder the app may save in, whose file loads. */
  const clusterChangeable = (cluster: Cluster): boolean => {
    if (cluster.listing.kind !== "cluster") return false;
    const team = cluster.key.folder === null ? null : tree?.teams.find((candidate) => candidate.item.root === cluster.key.folder);
    return cluster.key.folder === null || (team !== undefined && team !== null && canWrite(team.item));
  };
  const openCluster = (cluster: Cluster) => {
    setNotice(null);
    void onOpenCluster(cluster).then((why) => {
      if (why !== null) fail(why);
    });
  };
  const editCluster = async (cluster: Cluster) => {
    setNotice(null);
    const result = await commands.clusterFields(cluster.key);
    if (result.status === "ok") setDialog({ kind: "cluster", mode: { kind: "edit", key: cluster.key, fields: result.data } });
    else fail(errorText(t, "readCluster", result.error));
  };
  /** Whether a connection's file may be changed from here: a personal one, or one of a team
   *  folder the app may save in (the configuration checks again). */
  const changeable = (connection: Connection): boolean => {
    const team = teamOf(connection);
    return connection.key.folder === null || (team !== null && canWrite(team.item));
  };

  /** Whether a folder may be changed from here: a personal one, or one of a team folder the app
   *  may save in (the configuration checks again). */
  const folderChangeable = (folder: Folder): boolean => {
    const team = folder.team === null ? null : tree?.teams.find((candidate) => candidate.item.root === folder.team);
    return folder.team === null || (team !== undefined && team !== null && canWrite(team.item));
  };
  /** Shows `folder` where the core has just put it, its own folders open as they were at `from`. */
  const showFolder = (folder: TreeFolderItem_Serialize, from?: Folder) =>
    showChanged(
      { kind: "folder", team: folder.team, path: folder.path },
      (now) =>
        new Set([
          ...(from ? expandedAfterMove(now, from, folder) : now),
          ...keysToReveal({ folder: folder.team, id: folder.path }),
        ]),
    );
  const editFolder = async (folder: Folder) => {
    setNotice(null);
    const result = await commands.folderFields({ team: folder.team, path: folder.path });
    if (result.status === "ok") {
      setDialog({ kind: "folderDefaults", folder, form: formOf(result.data), said: sectionsSaid(result.data) });
    } else {
      fail(errorText(t, "readFolder", result.error));
    }
  };
  const duplicateFolder = async (folder: Folder) => {
    setNotice(null);
    const name = folder.path.slice(folder.path.lastIndexOf("/") + 1);
    const result = await commands.duplicateFolder({ team: folder.team, path: folder.path }, t("connections.copyName", { name }));
    if (result.status === "ok") {
      say(clearedAtPaths(result.data.cleared), result.data.cleared);
      await showFolder(result.data.folder);
    } else fail(errorText(t, "duplicateFolder", result.error));
  };
  /** Says what did not follow a server, or a folder's, that is somewhere else now. */
  const sayNotFollowed = (moved: Pick<FolderMovedItem_Serialize, "agentsOff" | "passwordsLost" | "passwordsLeft">) => {
    const said = [
      ...(moved.agentsOff.length > 0 ? [t("folders.agentsOff", { servers: moved.agentsOff.join(", ") })] : []),
      ...(moved.passwordsLost.length > 0 ? [t("folders.passwordsLost", { servers: moved.passwordsLost.join(", ") })] : []),
      ...(moved.passwordsLeft.length > 0 ? [t("folders.passwordsLeft", { servers: moved.passwordsLeft.join(", ") })] : []),
    ];
    setNotice(said.length > 0 ? { tone: notFollowedTone(moved), text: said.join(" ") } : null);
  };
  const folderMoved = (from: Folder, moved: FolderMovedItem_Serialize) => {
    closeDialog();
    void showFolder(moved.folder, from);
    sayNotFollowed(moved);
  };

  const closeFolder = async (team: Team) => {
    setNotice(null);
    const result = await commands.closeTeamFolder(team.item.root);
    if (result.status === "ok") {
      setSelection(null);
      await reload();
    } else {
      fail(errorText(t, "closeFolder", result.error));
    }
  };

  /** Starts a server's forwards, as its files say them, and says how many or why none. */
  const forwardsOf = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.forwardsStart(connection.key);
    if (result.status === "error") fail(errorText(t, "startForwards", result.error));
    else if (result.data.length === 0) inform(t("forwards.none", { name: displayName(connection) }));
    else inform(t(countedKey("forwards.started", result.data.length), { name: displayName(connection), count: String(result.data.length) }));
  };
  /** Opens a server in one of its tools (SSH-128, ADR-018): the core refuses what it must,
   *  saying why here; once started, the tool and its forward are in the Forwards view. */
  const startTool = async (key: ConnectionKeyItem_Serialize, tool: string) => {
    setNotice(null);
    const result = await commands.toolStart(key, tool);
    if (result.status === "error") fail(errorText(t, "startTool", result.error));
  };
  /** Opens a server: in the tool that opens instead of a terminal, else in a terminal. */
  const open = (connection: Connection) => {
    if (connection.listing.kind !== "server") return;
    const opener = openerOf(connection);
    if (opener !== null) void startTool(connection.key, opener.name);
    else onOpen(connection);
  };
  /** A server's tools in its menu: each "Open in …", the one that opens first. One that cannot
   *  start here is there all the same, disabled, saying what is missing. */
  const toolItems = (connection: Connection): MenuItem[] =>
    [...toolsOf(connection)]
      .sort((a, b) => Number(b.opens) - Number(a.opens))
      .map((tool) => {
        const named = toolName(tool.name, tool.builtIn);
        const missing = setupText(tool.setup);
        return {
          id: `tool-${tool.name}`,
          label: t("tools.openIn", { tool: t(named.key, { ...named.values }) }),
          ...(missing === null ? {} : { detail: t(missing.key, { ...missing.values }) }),
          disabled: missing !== null,
          onSelect: () => void startTool(connection.key, tool.name),
        };
      });
  /** Pins or unpins a server (SSH-137): the person's own, kept in the local store, never in a
   *  file of the server or of its team folder. */
  const setPinned = async (connection: Connection, pinned: boolean) => {
    setNotice(null);
    const result = pinned ? await commands.pinConnection(connection.key) : await commands.unpinConnection(connection.key);
    if (result.status === "error") fail(errorText(t, pinned ? "pin" : "unpin", result.error));
  };
  /** Shows or hides the CPU, memory and disk of a server, or of every one in a folder (ADR-041):
   *  the person's own too, for a team folder's as well, never in a file of theirs. */
  const figures = (target: FiguresTargetItem): MenuItem => {
    const on = tree !== null && showsFigures(tree.figures, target);
    return {
      id: "figures",
      label: t(on ? "figures.hide" : "figures.show"),
      onSelect: () => void setFigures(target, !on),
    };
  };
  const setFigures = async (target: FiguresTargetItem, on: boolean) => {
    setNotice(null);
    const result = await commands.setServerFigures(target, on);
    if (result.status === "error") fail(errorText(t, "showFigures", result.error));
  };
  const edit = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.connectionFields(connection.key);
    if (result.status === "ok") {
      setDialog({ kind: "edit", key: connection.key, form: formOf(result.data), said: sectionsSaid(result.data) });
    } else {
      fail(errorText(t, "read", result.error));
    }
  };
  const duplicate = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.duplicateConnection(connection.key, t("connections.copyName", { name: displayName(connection) }));
    if (result.status === "ok") {
      say(clearedHere(result.data.cleared, "server"), result.data.cleared);
      await showServer(result.data.key);
    } else fail(errorText(t, "duplicate", result.error));
  };
  /** Moves a personal server by dragging it onto a personal folder. */
  const move = async (connection: Connection, folder: string) => {
    if (folder === folderOf(connection.key.id)) return;
    setNotice(null);
    const result = await commands.moveConnection(connection.key, folder, null);
    if (result.status === "ok") {
      sayNotFollowed(result.data);
      await showServer(result.data.key);
    } else fail(errorText(t, "move", result.error));
  };
  const focusTree = () => treeRef.current?.focus();
  const closeDialog = () => {
    setDialog({ kind: "none" });
    focusTree();
  };
  const afterSaved = (key: ConnectionKeyItem_Serialize) => {
    closeDialog();
    void showServer(key);
  };
  /** What was removed from the path of a connection just added. */
  const afterCleared = (cleared: readonly ClearedItem[]) => say(clearedHere(cleared, "server"), cleared);
  /** Where the password of the server that a changed connection was may still be. */
  const afterPasswordsLeft = (entries: readonly string[]) => fail(t("left.unusedPasswords", { entries: entries.join(", ") }));
  /** Saved while its editor stays open (to test it): the tree shows it as it is now. */
  const afterChanged = (key: ConnectionKeyItem_Serialize) => void showServer(key);

  /** "Open all…" for these servers (SSH-138): as tabs, as a grid, or as a grid typing together.
   *  Only those that open in a terminal count; with none, the items are off. */
  const openManyItems = (servers: readonly Connection[]): MenuItem[] => {
    const count = openable(servers, (connection) => openerOf(connection) !== null).length;
    const many = String(count);
    return [
      { id: "openAllTabs", label: t("openMany.tabs", { count: many }), disabled: count === 0, onSelect: () => onOpenMany(servers, "tabs", false) },
      { id: "openAllGrid", label: t("openMany.grid", { count: many }), disabled: count === 0, onSelect: () => onOpenMany(servers, "grid", false) },
      { id: "openAllGroup", label: t("openMany.gridGroup", { count: many }), disabled: count === 0, onSelect: () => onOpenMany(servers, "grid", true) },
    ];
  };

  const menuItems = (row: Row): MenuItem[] => {
    if (row.kind === "folder" || row.kind === "team") {
      const items: MenuItem[] = [
        row.expanded
          ? { id: "collapse", label: t("tree.collapse"), onSelect: () => toggleRow(row, false) }
          : { id: "expand", label: t("tree.expand"), onSelect: () => toggleRow(row, true) },
      ];
      const [team, path] = row.kind === "team" ? [row.team.item.root, ""] : [row.folder.team, row.folder.path];
      items.push(...openManyItems(serversUnder(row.kind === "team" ? row.team.root : row.folder)));
      items.push({
        id: "groupOpen",
        label: t("groups.folder"),
        disabled: !folderHasConnected(team, path),
        onSelect: () => onGroupFolder(team, path),
      });
      items.push({ id: "runCommand", label: t("runner.folderEntry"), onSelect: () => onRunInFolder(team, path) });
      items.push(figures({ kind: "folder", folder: { team, path } }));
      const folder = row.kind === "team" ? row.team.root : row.folder;
      if (folderChangeable(folder)) {
        items.push({ id: "newFolder", label: t("folders.new"), onSelect: () => setDialog({ kind: "newFolder", parent: folder }) });
        if (row.kind === "folder") {
          items.push(
            { id: "folderDefaults", label: t("folders.defaults"), disabled: folder.problem !== null, onSelect: () => void editFolder(folder) },
            { id: "renameFolder", label: t("folders.rename"), onSelect: () => setDialog({ kind: "renameFolder", folder }) },
            { id: "duplicateFolder", label: t("connections.duplicate"), onSelect: () => void duplicateFolder(folder) },
            { id: "moveFolder", label: t("connections.move"), onSelect: () => setDialog({ kind: "moveFolder", folder }) },
            { id: "deleteFolder", label: t("connections.delete"), danger: true, onSelect: () => setDialog({ kind: "deleteFolder", folder }) },
          );
        }
      }
      if (row.kind === "team") {
        const need = teamNeed(row.team.item);
        if (need.kind === "trust") items.push({ id: "trust", label: t("teams.trust"), onSelect: () => void trust(row.team) });
        if (need.kind === "review") {
          items.push({ id: "review", label: t("teams.review"), onSelect: () => setDialog({ kind: "review", team: row.team }) });
        }
        if (row.team.item.trust.kind !== "unreachable") {
          items.push(
            row.team.item.readOnly
              ? { id: "writable", label: t("teams.allowSaving"), onSelect: () => void setReadOnly(row.team, false) }
              : { id: "readOnly", label: t("teams.makeReadOnly"), onSelect: () => void setReadOnly(row.team, true) },
          );
        }
        items.push({ id: "close", label: t("teams.close"), onSelect: () => void closeFolder(row.team) });
      }
      return items;
    }
    if (row.kind === "cluster") {
      return [
        { id: "openCluster", label: t("clusters.open"), disabled: row.cluster.listing.kind !== "cluster", onSelect: () => openCluster(row.cluster) },
        { id: "editCluster", label: t("clusters.edit"), disabled: !clusterChangeable(row.cluster), onSelect: () => void editCluster(row.cluster) },
      ];
    }
    const connection = row.connection;
    const loads = connection.listing.kind === "server";
    // A server that opens in a tool: its "Open" is that tool's, first among its tools.
    const opensInTool = openerOf(connection) !== null;
    const tools = toolItems(connection);
    const openItems: MenuItem[] = opensInTool
      ? tools
      : [{ id: "open", label: t("connections.open"), disabled: !loads, onSelect: () => open(connection) }, ...tools];
    const files: MenuItem = {
      id: "files",
      label: t("connections.openFiles"),
      disabled: connection.listing.kind !== "server" || connection.listing.protocol !== "ssh",
      onSelect: () => onOpenFiles(connection),
    };
    // The forwards of its files, started with no terminal (SSH-68).
    const startForwards: MenuItem = {
      id: "forwards",
      label: t("forwards.start"),
      disabled: connection.listing.kind !== "server" || connection.listing.protocol !== "ssh",
      onSelect: () => void forwardsOf(connection),
    };
    // Pinning is the person's, whoever may change the server's file.
    const pinned = isPinned(atHand, connection.key);
    const pin: MenuItem = pinned
      ? { id: "unpin", label: t("atHand.unpin"), onSelect: () => void setPinned(connection, false) }
      : { id: "pin", label: t("atHand.pin"), disabled: !loads, onSelect: () => void setPinned(connection, true) };
    const serverFigures: MenuItem = {
      ...figures({ kind: "server", key: connection.key }),
      disabled: connection.listing.kind !== "server" || connection.listing.protocol !== "ssh",
    };
    // A team folder's connection the app may not change (not trusted, read-only, out of
    // reach): opened from here, and a read-only one viewed in the editor.
    if (!changeable(connection)) {
      const team = teamOf(connection);
      const items: MenuItem[] = [...openItems, files, startForwards, pin, serverFigures];
      if (team?.item.readOnly && team.item.trust.kind === "trusted") {
        items.push({ id: "view", label: t("connections.view"), disabled: !loads, onSelect: () => void view(connection) });
      }
      return items;
    }
    return [
      ...openItems,
      files,
      startForwards,
      pin,
      serverFigures,
      { id: "edit", label: t("connections.edit"), disabled: !loads, onSelect: () => void edit(connection) },
      { id: "duplicate", label: t("connections.duplicate"), disabled: !loads, onSelect: () => void duplicate(connection) },
      { id: "move", label: t("connections.move"), onSelect: () => setDialog({ kind: "move", connection }) },
      { id: "delete", label: t("connections.delete"), danger: true, onSelect: () => setDialog({ kind: "delete", connection }) },
    ];
  };
  const menuAtRow = (row: Row) => {
    const box = document.getElementById(rowId(row))?.getBoundingClientRect();
    setMenu({ row, x: box ? box.left + box.width / 2 : 0, y: box ? box.bottom : 0 });
  };

  const onTreeKey = (event: React.KeyboardEvent) => {
    const moved = movedSelection(event.key, index, rows.length);
    if (moved !== null) {
      event.preventDefault();
      goTo(moved, event.shiftKey ? "range" : toggles(event) ? "move" : "only");
      return;
    }
    if (!current) return;
    const next = rows[index + 1];
    if (event.key === "ArrowRight" && (current.kind === "folder" || current.kind === "team")) {
      event.preventDefault();
      if (!current.expanded) toggleRow(current, true);
      else if (next && next.depth > current.depth) goTo(index + 1, "only");
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      if ((current.kind === "folder" || current.kind === "team") && current.expanded && terms.length === 0) {
        toggleRow(current, false);
      } else {
        const parent = parentIndex(rows, index);
        if (parent >= 0) goTo(parent, "only");
      }
    } else if (event.key === " " && event.ctrlKey) {
      event.preventDefault();
      goTo(index, "toggle");
    } else if (event.key === LIST_KEYS.open) {
      event.preventDefault();
      if (current.kind === "server") open(current.connection);
      else if (current.kind === "cluster") openCluster(current.cluster);
      else toggleRow(current);
    } else if (
      event.key === LIST_KEYS.edit &&
      current.kind === "server" &&
      changeable(current.connection) &&
      current.connection.listing.kind === "server"
    ) {
      event.preventDefault();
      void edit(current.connection);
    } else if (event.key === LIST_KEYS.edit && current.kind === "folder" && folderChangeable(current.folder)) {
      event.preventDefault();
      setDialog({ kind: "renameFolder", folder: current.folder });
    } else if (event.key === LIST_KEYS.delete && current.kind === "folder" && folderChangeable(current.folder)) {
      event.preventDefault();
      setDialog({ kind: "deleteFolder", folder: current.folder });
    } else if (event.key === LIST_KEYS.edit && current.kind === "cluster" && clusterChangeable(current.cluster)) {
      event.preventDefault();
      void editCluster(current.cluster);
    } else if (event.key === LIST_KEYS.delete && current.kind === "server" && changeable(current.connection)) {
      event.preventDefault();
      setDialog({ kind: "delete", connection: current.connection });
    } else if (event.key === LIST_KEYS.menu || (event.shiftKey && event.key === LIST_KEYS.menuWithShift)) {
      event.preventDefault();
      if (menuOfChosen(current, chosen, rows)) {
        const box = currentId ? document.getElementById(currentId)?.getBoundingClientRect() : undefined;
        setChosenMenu({ x: box ? box.left + box.width / 2 : 0, y: box ? box.bottom : 0 });
      } else {
        menuAtRow(current);
      }
    }
  };

  const onFilterKey = (event: React.KeyboardEvent) => {
    if (event.key === "Escape" && filter !== "") {
      event.preventDefault();
      setFilter("");
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      if (!current && rows[0]) setSelection(selectionOf(rows[0]));
      focusTree();
    } else if (event.key === "Enter") {
      // CONN-4: Enter opens the selected match, else the first.
      event.preventDefault();
      const target = selectedServer ?? rows.find((row) => row.kind === "server")?.connection;
      if (target) {
        setSelection({ kind: "server", key: target.key });
        open(target);
      }
    }
  };

  // Dragging a server onto a folder moves it there; the tree's empty space is the top.
  useEffect(() => {
    if (!drag) return;
    const onMove = (event: PointerEvent) => {
      const moving = drag.moving || Math.hypot(event.clientX - drag.x, event.clientY - drag.y) > DRAG_DISTANCE;
      const under = document.elementFromPoint(event.clientX, event.clientY)?.closest<HTMLElement>("[data-drop-folder]");
      const target = moving && under ? (under.dataset.dropFolder ?? null) : null;
      if (moving !== drag.moving || target !== drag.target) setDrag({ ...drag, moving, target });
    };
    const onUp = () => {
      if (drag.moving && drag.target !== null) void move(drag.connection, drag.target);
      setDrag(null);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") setDrag(null);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey);
    };
  });

  const loaded = state.kind === "loaded";
  const empty = loaded && state.count === 0 && (tree?.teams.length ?? 0) === 0 && (tree?.root.folders.length ?? 0) === 0;
  // The team folders that wait for the person: each says so, with what does it.
  const waiting = (tree?.teams ?? []).filter((team) => teamNeed(team.item).kind !== "none");
  const matching = serverCount(rows);
  return (
    <aside id="connections-panel" className="sidebar" aria-labelledby="connections-title">
      <div className="sidebar-header">
        <h2 id="connections-title" className="sidebar-title">
          {t("views.connections")}
        </h2>
        <button
          type="button"
          className="icon-button"
          aria-label={t("profiles.manage")}
          title={t("profiles.manage")}
          onClick={() => setDialog({ kind: "profiles" })}
        >
          <Icon name="profiles" />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label={openFolder}
          title={openFolder}
          onClick={() => setDialog({ kind: "openFolder" })}
        >
          <Icon name="teamFolder" />
        </button>
        {/* New connection is the panel's one primary action; its arrow holds the other ways to
            add one (SpelaionDB's ADR-099 and ADR-106): one control, not more buttons. */}
        <div className="split-button add-connection">
          <button type="button" className="button button-primary" aria-label={add} title={add} onClick={() => setDialog({ kind: "add" })}>
            <Icon name="add" />
          </button>
          <button
            type="button"
            className="button button-primary"
            aria-label={moreWays}
            title={moreWays}
            aria-haspopup="menu"
            aria-expanded={addMenu !== null}
            onClick={(event) => {
              const box = event.currentTarget.getBoundingClientRect();
              setAddMenu({ x: box.left, y: box.bottom });
            }}
          >
            <Icon name="chevronOpen" />
          </button>
        </div>
        <button
          type="button"
          className="icon-button"
          aria-label={hide}
          title={shownKeys("toggle_side_panel") === "" ? hide : t("withShortcut", { label: hide, shortcut: shownKeys("toggle_side_panel") })}
          onClick={onHide}
        >
          <Icon name="hideSidePanel" />
        </button>
      </div>
      {quickShown && (
      <div className="quick-connect">
        <div className="tree-filter quick-connect-field">
          <Icon name="session" />
          <input
            ref={quickRef}
            className="tree-filter-input input-code"
            aria-label={t("quick.label")}
            aria-describedby={quickProblem !== null ? "quick-connect-problem" : undefined}
            aria-invalid={quickProblem !== null ? true : undefined}
            placeholder={t("quick.placeholder")}
            spellCheck={false}
            autoComplete="off"
            value={quick}
            disabled={quickOpening}
            onChange={(event) => {
              setQuick(event.target.value);
              setQuickProblem(null);
            }}
            onKeyDown={(event) => {
              if (event.key === "Enter") {
                event.preventDefault();
                void submitQuick();
              } else if (event.key === "Escape") {
                // Escape clears what was typed, and then puts the field away.
                if (quick === "" && quickProblem === null) {
                  setQuickShown(false);
                  setQuickLegacy(false);
                  focusTree();
                }
                setQuick("");
                setQuickProblem(null);
              }
            }}
          />
        </div>
        {quick.trim() !== "" && !quick.trim().toLowerCase().startsWith("telnet://") && (
          <label className="check-field quick-connect-legacy">
            <input
              type="checkbox"
              className="checkbox"
              checked={quickLegacy}
              onChange={(event) => setQuickLegacy(event.target.checked)}
            />
            <span>{t("quick.legacy")}</span>
          </label>
        )}
        {quickLegacy && <p className="dialog-warning quick-connect-warning">{t("legacy.warning")}</p>}
        {quickProblem !== null && (
          <p id="quick-connect-problem" className="field-error quick-connect-problem">
            <Icon name="error" />
            {quickProblem}
          </p>
        )}
      </div>
      )}
      {terms.length === 0 && (
        <AtHandList
          atHand={atHand}
          onOpen={onOpenAtHand}
          onMenu={(connection, x, y) => setMenu({ row: { kind: "server", connection, depth: 0 }, x, y })}
        />
      )}
      {loaded && !empty && (
        <div className="tree-filter">
          <Icon name="search" />
          <input
            ref={filterRef}
            type="search"
            className="tree-filter-input"
            aria-label={filterLabel}
            title={filterKeys === "" ? filterLabel : t("withShortcut", { label: filterLabel, shortcut: filterKeys })}
            placeholder={t("tree.filterPlaceholder")}
            spellCheck={false}
            autoComplete="off"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            onKeyDown={onFilterKey}
          />
          {filter === "" && filterKeys !== "" && (
            <kbd className="tree-filter-key" aria-hidden="true">
              {filterKeys}
            </kbd>
          )}
          {/* What the filter shows, opened at once (SSH-138). */}
          {terms.length > 0 && serverCount(rows) > 0 && (
            <button
              type="button"
              className="icon-button tree-filter-open"
              aria-label={t("openMany.shown")}
              title={t("openMany.shown")}
              aria-haspopup="menu"
              aria-expanded={shownMenu !== null}
              onClick={(event) => {
                const box = event.currentTarget.getBoundingClientRect();
                setShownMenu({ x: box.left, y: box.bottom });
              }}
            >
              <Icon name="openMany" />
            </button>
          )}
        </div>
      )}
      {state.kind === "loading" && <p className="sidebar-status">{t("connections.loading")}</p>}
      {state.kind === "failed" && (
        <p className="sidebar-banner" role="alert">
          <Icon name="error" />
          <span>{state.message}</span>
        </p>
      )}
      {empty && (
        <EmptyState
          title={t("connections.emptyTitle")}
          text={t("connections.emptyText")}
          action={{ label: add, onClick: () => setDialog({ kind: "add" }) }}
        />
      )}
      {loaded && !empty && terms.length > 0 && (
        <p className="tree-count" role="status">
          {matching === 0 ? t("tree.noMatch") : t("tree.matches", { count: matching })}
        </p>
      )}
      {loaded && !empty && (
        <ul
          ref={treeRef}
          className="connection-tree"
          role="tree"
          aria-label={t("connections.listLabel")}
          aria-multiselectable="true"
          tabIndex={0}
          aria-activedescendant={currentId ?? undefined}
          data-drop-folder=""
          data-drop-target={drag?.target === "" || undefined}
          data-dragging={drag?.moving || undefined}
          onKeyDown={onTreeKey}
          onFocus={() => {
            if (!current && !awaited && rows[0]) setSelection(selectionOf(rows[0]));
          }}
        >
          {rows.map((row, at) => (
            <TreeRow
              key={rowId(row)}
              row={row}
              selected={showsSelected(row, chosen, isSelected(row, selection))}
              connected={row.kind === "server" && connected.has(keyText(row.connection.key))}
              fromProposal={row.kind === "server" && marked.has(keyText(row.connection.key))}
              dropTarget={row.kind === "folder" && row.folder.team === null && drag?.target === row.folder.path}
              onSelect={(how) => goTo(at, how)}
              onToggle={() => toggleRow(row)}
              onOpen={() => {
                if (row.kind === "server") open(row.connection);
                else if (row.kind === "cluster") openCluster(row.cluster);
              }}
              onMenu={(x, y) => {
                // On one of the servers chosen, their menu; elsewhere the row's own, it alone selected.
                if (menuOfChosen(row, chosen, rows)) {
                  setSelection(selectionOf(row));
                  setChosenMenu({ x, y });
                } else {
                  goTo(at, "only");
                  setMenu({ row, x, y });
                }
              }}
              onDragStart={(x, y) => {
                if (row.kind === "server" && row.connection.key.folder === null) {
                  setDrag({ connection: row.connection, x, y, moving: false, target: null });
                }
              }}
            />
          ))}
        </ul>
      )}
      {loaded && tree?.teamsProblem != null && (
        <p className="sidebar-banner" role="alert">
          <Icon name="broken" />
          <span>{t("teams.listProblem", { detail: problemText(t, tree.teamsProblem) })}</span>
        </p>
      )}
      {loaded && tree?.figures.problem != null && (
        <p className="sidebar-banner" role="alert">
          <Icon name="broken" />
          <span>{t("figures.problem", { detail: problemText(t, tree.figures.problem) })}</span>
        </p>
      )}
      {waiting.map((team) => (
        <TeamBanner
          key={team.item.root}
          team={team}
          onTrust={() => void trust(team)}
          onReview={() => setDialog({ kind: "review", team })}
        />
      ))}
      {selectedServer?.listing.kind === "broken" && (
        <p className="sidebar-banner" role="status">
          <Icon name="broken" />
          <span>{problemText(t, selectedServer.listing.problem)}</span>
        </p>
      )}
      {current?.kind === "folder" && current.folder.problem !== null && (
        <p className="sidebar-banner" role="status">
          <Icon name="broken" />
          <span>{t("tree.folderProblem", { detail: problemText(t, current.folder.problem) })}</span>
        </p>
      )}
      {notice !== null && (
        <p className={notice.tone === "info" ? "sidebar-banner banner-info" : "sidebar-banner"} role={notice.tone === "info" ? "status" : "alert"}>
          <Icon name={notice.tone === "info" ? "info" : "error"} />
          <span>{notice.text}</span>
        </p>
      )}
      {loaded && (
        <p className="tree-footer">{t("tree.openSessions", { count: String(openSessions) })}</p>
      )}
      {addMenu && (
        <Menu
          x={addMenu.x}
          y={addMenu.y}
          label={moreWays}
          items={[
            ...IMPORT_SOURCES.map((source) => ({
              id: `import-${source}`,
              label: t(sourceKey(source, "menu")),
              onSelect: () => setDialog({ kind: "import", source }),
            })),
            ...(tree ? [{ id: "newFolder", label: t("folders.new"), onSelect: () => setDialog({ kind: "newFolder", parent: tree.root }) }] : []),
            {
              id: "newCluster",
              label: t("clusters.add"),
              onSelect: () => setDialog({ kind: "cluster", mode: { kind: "add", places: savePlaces(tree?.teams.map((team) => team.item) ?? []) } }),
            },
            {
              id: "quick",
              label: t("quick.label"),
              onSelect: () => {
                setQuickShown(true);
                setQuickFocus((n) => n + 1);
              },
            },
          ]}
          onClose={() => setAddMenu(null)}
        />
      )}
      {shownMenu && (
        <Menu
          x={shownMenu.x}
          y={shownMenu.y}
          label={t("openMany.shown")}
          items={openManyItems(rows.flatMap((row) => (row.kind === "server" ? [row.connection] : [])))}
          onClose={() => setShownMenu(null)}
        />
      )}
      {chosenMenu && (
        <Menu
          x={chosenMenu.x}
          y={chosenMenu.y}
          label={t("openMany.chosen", { count: String(chosenServers(chosen, rows).length) })}
          items={openManyItems(chosenServers(chosen, rows))}
          onClose={() => setChosenMenu(null)}
        />
      )}
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("connections.actions", {
            name:
              menu.row.kind === "server"
                ? displayName(menu.row.connection)
                : menu.row.kind === "cluster"
                  ? clusterName(menu.row.cluster)
                  : (rowFolder(menu.row)?.name ?? ""),
          })}
          items={menuItems(menu.row)}
          onClose={() => setMenu(null)}
        />
      )}
      {dialog.kind === "add" && (
        <ConnectionDialog
          mode={{ kind: "add", places: savePlaces(tree?.teams.map((team) => team.item) ?? []) }}
          initial={EMPTY_FORM}
          said={NEW_SERVER_SECTIONS}
          onCancel={closeDialog}
          onSaved={afterSaved}
          onChanged={afterChanged}
          onCleared={afterCleared}
          onPasswordsLeft={afterPasswordsLeft}
        />
      )}
      {dialog.kind === "edit" && (
        <ConnectionDialog
          mode={{ kind: "edit", key: dialog.key }}
          initial={dialog.form}
          said={dialog.said}
          onCancel={closeDialog}
          onSaved={afterSaved}
          onChanged={afterChanged}
          onCleared={afterCleared}
          onPasswordsLeft={afterPasswordsLeft}
        />
      )}
      {dialog.kind === "view" && (
        <ConnectionDialog
          mode={{ kind: "view", key: dialog.key }}
          initial={dialog.form}
          said={dialog.said}
          onCancel={closeDialog}
          onSaved={afterSaved}
          onChanged={afterChanged}
          onCleared={afterCleared}
          onPasswordsLeft={afterPasswordsLeft}
        />
      )}
      {dialog.kind === "profiles" && <ProfilesDialog onClose={closeDialog} />}
      {dialog.kind === "move" && tree && (
        <MoveConnection
          connection={dialog.connection}
          targets={moveTargetsAcross(tree, canWrite)}
          onCancel={closeDialog}
          onMoved={(moved) => {
            sayNotFollowed(moved);
            afterSaved(moved.key);
          }}
        />
      )}
      {dialog.kind === "newFolder" && (
        <NewFolder
          parent={dialog.parent}
          onCancel={closeDialog}
          onCreated={(folder) => {
            closeDialog();
            void showFolder(folder);
          }}
        />
      )}
      {dialog.kind === "folderDefaults" && (
        <ConnectionDialog
          mode={{
            kind: "folder",
            folder: dialog.folder,
            onSaved: () => {
              closeDialog();
              void reload();
            },
          }}
          initial={dialog.form}
          said={dialog.said}
          onCancel={closeDialog}
          onSaved={afterSaved}
          onChanged={afterChanged}
          onCleared={afterCleared}
          onPasswordsLeft={afterPasswordsLeft}
        />
      )}
      {dialog.kind === "renameFolder" && (
        <RenameFolder folder={dialog.folder} onCancel={closeDialog} onRenamed={(moved) => folderMoved(dialog.folder, moved)} />
      )}
      {dialog.kind === "moveFolder" && tree && (
        <MoveFolder
          folder={dialog.folder}
          targets={moveTargetsAcross(tree, canWrite)}
          onCancel={closeDialog}
          onMoved={(moved) => folderMoved(dialog.folder, moved)}
        />
      )}
      {dialog.kind === "deleteFolder" && (
        <DeleteFolder
          folder={dialog.folder}
          onCancel={closeDialog}
          onDeleted={(passwordsLeft) => {
            sayNotFollowed({ agentsOff: [], passwordsLost: [], passwordsLeft: [...passwordsLeft] });
            closeDialog();
            setSelection(null);
            void reload();
          }}
        />
      )}
      {dialog.kind === "import" && <ImportFrom key={dialog.source} source={dialog.source} onCancel={closeDialog} onImported={() => void reload()} />}
      {dialog.kind === "cluster" && (
        <ClusterDialog
          mode={dialog.mode}
          onCancel={closeDialog}
          onSaved={(key, cleared) => {
            say(clearedHere(cleared, "cluster"), cleared);
            closeDialog();
            void showChanged({ kind: "cluster", key }, (now) => new Set([...now, ...(key.folder === null ? [] : [folderKey(key.folder, "")])]));
          }}
        />
      )}
      {dialog.kind === "openFolder" && (
        <OpenTeamFolder
          onCancel={closeDialog}
          onOpened={(root) => {
            closeDialog();
            void showChanged({ kind: "folder", team: root, path: "" }, (now) => new Set([...now, folderKey(root, "")]));
          }}
        />
      )}
      {dialog.kind === "review" && (
        <ReviewChanges
          root={dialog.team.item.root}
          name={dialog.team.item.name}
          onClose={(accepted) => {
            closeDialog();
            if (accepted) void reload();
          }}
        />
      )}
      {dialog.kind === "delete" && (
        <DeleteConnection
          connection={dialog.connection}
          onCancel={closeDialog}
          onDeleted={(passwordsLeft) => {
            sayNotFollowed({ agentsOff: [], passwordsLost: [], passwordsLeft: [...passwordsLeft] });
            closeDialog();
            setSelection(null);
            void reload();
          }}
        />
      )}
    </aside>
  );
}

function rowId(row: Row): string {
  const text = (() => {
    switch (row.kind) {
      case "folder":
        return `folder:${folderKey(row.folder.team, row.folder.path)}`;
      case "team":
        return `folder:${folderKey(row.team.root.team, row.team.root.path)}`;
      case "server":
        return `server:${keyText(row.connection.key)}`;
      case "cluster":
        return `cluster:${row.cluster.key.folder ?? ""}\u0000${row.cluster.key.id}`;
      default: {
        const unknown: never = row;
        return unknown;
      }
    }
  })();
  return `tree-${encodeURIComponent(text)}`;
}

/** What a team folder that waits for the person says, and the action that does it: trusting
 *  it (nothing of it is used before), or reviewing what changed since. */
function TeamBanner({ team, onTrust, onReview }: { team: Team; onTrust: () => void; onReview: () => void }) {
  const { t } = useTranslation("shell");
  const need = teamNeed(team.item);
  switch (need.kind) {
    case "none":
      return null;
    case "trust":
      return (
        <div className="team-banner" role="status">
          <Icon name="teamFolder" />
          <span className="team-banner-text">{t("teams.untrusted", { name: team.item.name })}</span>
          <button type="button" className="button" onClick={onTrust}>
            {t("teams.trust")}
          </button>
        </div>
      );
    case "review":
      return (
        <div className="team-banner" role="status">
          <Icon name="teamFolder" />
          <span className="team-banner-text">{t("teams.changed", { name: team.item.name, count: need.changes })}</span>
          <button type="button" className="button" onClick={onReview}>
            {t("teams.review")}
          </button>
        </div>
      );
    case "unreachable":
      return (
        <div className="team-banner" role="status">
          <Icon name="teamFolder" />
          <span className="team-banner-text">{t("teams.unreachable", { name: team.item.name })}</span>
        </div>
      );
    default: {
      const unknown: never = need;
      return unknown;
    }
  }
}

const PLATFORM = platformOf(navigator.userAgent);

/** Whether a click or an arrow carries the key that adds to what is chosen (SSH-230): Ctrl, ⌘ on
 *  macOS, where Ctrl+click is the right button. */
function toggles(event: { readonly ctrlKey: boolean; readonly metaKey: boolean }): boolean {
  return PLATFORM === "macos" ? event.metaKey : event.ctrlKey;
}

/** How a click on a server chooses: Shift ranges from the anchor, Ctrl (⌘) adds or takes away. */
function choosingOf(event: React.MouseEvent): Choosing {
  if (event.shiftKey) return "range";
  return toggles(event) ? "toggle" : "only";
}

function TreeRow({
  row,
  selected,
  connected,
  fromProposal,
  dropTarget,
  onSelect,
  onToggle,
  onOpen,
  onMenu,
  onDragStart,
}: {
  row: Row;
  selected: boolean;
  /** A server with a connected session: a dot on its icon, and said in words (SSH-196). */
  connected: boolean;
  /** A server added from an agent's proposal (ADR-035 §8): a small mark beside its name. */
  fromProposal: boolean;
  dropTarget: boolean;
  /** A click on the row: a server's is chosen as its modifier keys say (SSH-230); a folder's
   *  is always a plain one. */
  onSelect: (how: Choosing) => void;
  onToggle: () => void;
  onOpen: () => void;
  onMenu: (x: number, y: number) => void;
  onDragStart: (x: number, y: number) => void;
}) {
  const { t } = useTranslation("shell");
  // The indent is the row's depth, a value only the page knows: a custom property, not a size.
  const indent = (element: HTMLLIElement | null) => element?.style.setProperty("--depth", String(row.depth));
  const onContextMenu = (event: React.MouseEvent) => {
    event.preventDefault();
    onMenu(event.clientX, event.clientY);
  };
  if (row.kind === "team") {
    const team = row.team;
    const need = teamNeed(team.item);
    return (
      <li
        id={rowId(row)}
        ref={indent}
        role="treeitem"
        aria-level={row.depth + 1}
        aria-selected={selected}
        aria-expanded={row.expanded}
        className="tree-row tree-folder tree-team"
        title={team.item.root}
        onContextMenu={onContextMenu}
        onClick={() => {
          onSelect("only");
          onToggle();
        }}
      >
        <Icon name={row.expanded ? "chevronOpen" : "chevronClosed"} />
        <Icon name="teamFolder" />
        <span className="connection-text">
          <span className="connection-name">{team.item.name}</span>
          {need.kind === "trust" && <span className="connection-broken">{t("teams.notTrusted")}</span>}
          {need.kind === "review" && <span className="connection-broken">{t("teams.toReview", { count: need.changes })}</span>}
          {need.kind === "unreachable" && <span className="connection-broken">{t("teams.unreachableShort")}</span>}
          {team.item.readOnly && <span className="badge tone-neutral">{t("teams.readOnly")}</span>}
        </span>
      </li>
    );
  }
  if (row.kind === "folder") {
    const folder = row.folder;
    return (
      <li
        id={rowId(row)}
        ref={indent}
        role="treeitem"
        aria-level={row.depth + 1}
        aria-selected={selected}
        aria-expanded={row.expanded}
        className="tree-row tree-folder"
        data-drop-folder={folder.team === null ? folder.path : undefined}
        data-drop-target={dropTarget || undefined}
        title={folder.description ?? undefined}
        onContextMenu={onContextMenu}
        onClick={() => {
          onSelect("only");
          onToggle();
        }}
      >
        <Icon name={row.expanded ? "chevronOpen" : "chevronClosed"} />
        <Icon name={row.expanded ? "folderOpen" : "folder"} />
        <span className="connection-text">
          <span className="connection-name">{folder.name}</span>
          {folder.problem !== null && <span className="connection-broken">{t("connections.broken")}</span>}
        </span>
      </li>
    );
  }
  // A cluster entry is never among the servers chosen together: a click selects it alone.
  if (row.kind === "cluster") return <ClusterRow row={row} selected={selected} onSelect={() => onSelect("only")} onOpen={onOpen} onMenu={onMenu} />;
  const connection = row.connection;
  const listing = connection.listing;
  // A server that opens in a tool instead of a terminal says which (SSH-128).
  const opener = openerOf(connection);
  const openerName = opener === null ? null : toolName(opener.name, opener.builtIn);
  // In the tree, a file that does not load is named by its file, its folder being above it.
  const name = listing.kind === "server" ? displayName(connection) : connection.key.id.slice(folderOf(connection.key.id).length).replace(/^\//, "");
  // Whether it is connected, in words: the icon's name and the row's tooltip, never the dot alone.
  const state = connected ? t("tree.connected") : t("tree.notConnected");
  return (
    <li
      id={rowId(row)}
      ref={indent}
      role="treeitem"
      aria-level={row.depth + 1}
      aria-selected={selected}
      className="tree-row"
      title={listing.kind === "server" ? t("tree.serverTitle", { name, host: listing.host, state }) : undefined}
      onContextMenu={onContextMenu}
      onClick={(event) => onSelect(choosingOf(event))}
      onDoubleClick={onOpen}
      onPointerDown={(event) => {
        if (event.button === 0) onDragStart(event.clientX, event.clientY);
      }}
    >
      <span className="tree-spacer" aria-hidden="true" />
      {listing.kind === "server" ? (
        <span className="connection-icon" role="img" aria-label={state}>
          <Icon name={opener !== null ? "tool" : "connection"} />
          {connected && <span className="status-dot" />}
        </span>
      ) : (
        <Icon name="broken" />
      )}
      <span className="connection-text">
        <span className="connection-name">{name}</span>
        {fromProposal && (
          <span className="connection-mark" role="img" aria-label={t("tree.fromProposal")} title={t("tree.fromProposal")}>
            <Icon name="fromAgent" />
          </span>
        )}
        {openerName !== null && (
          <span className="badge tone-neutral" title={t("tools.opensIn", { tool: t(openerName.key, { ...openerName.values }) })}>
            {t(openerName.key, { ...openerName.values })}
          </span>
        )}
        {listing.kind === "server" && listing.environment && <EnvironmentBadge environment={listing.environment} />}
        {listing.kind === "server" ? (
          <span className="connection-host">{listing.protocol === "local" ? t("protocols.local") : listing.host}</span>
        ) : (
          <span className="connection-broken">{t("connections.broken")}</span>
        )}
      </span>
      <button
        type="button"
        className="icon-button row-action"
        tabIndex={-1}
        aria-label={t("connections.actions", { name: displayName(connection) })}
        title={t("connections.actions", { name: displayName(connection) })}
        onPointerDown={(event) => event.stopPropagation()}
        onClick={(event) => {
          event.stopPropagation();
          const box = event.currentTarget.getBoundingClientRect();
          onMenu(box.left, box.bottom);
        }}
      >
        <Icon name="more" />
      </button>
    </li>
  );
}

/** A cluster entry's row (SSH-199): its name, its environment type and, when it does not open
 *  as it is, where it stands in words, as the configuration answered. */
function ClusterRow({
  row,
  selected,
  onSelect,
  onOpen,
  onMenu,
}: {
  row: Extract<Row, { kind: "cluster" }>;
  selected: boolean;
  onSelect: () => void;
  onOpen: () => void;
  onMenu: (x: number, y: number) => void;
}) {
  const { t } = useTranslation("shell");
  const indent = (element: HTMLLIElement | null) => element?.style.setProperty("--depth", String(row.depth));
  const cluster = row.cluster;
  const listing = cluster.listing;
  const name = clusterName(cluster);
  const state = (() => {
    switch (listing.kind) {
      case "broken":
        return t("connections.broken");
      case "unreachable":
        return t("clusters.state.unreachable");
      case "cluster":
        switch (listing.state.kind) {
          case "ready":
            return null;
          case "untrusted":
            return t("clusters.state.untrusted");
          case "toReview":
            return t("clusters.state.toReview");
          case "missingValues":
            return t("clusters.state.missingValues", { count: String(listing.state.names.length) });
          case "invalid":
            return t("clusters.state.invalid");
          case "gone":
            return t("clusters.state.gone");
          case "unreachable":
            return t("clusters.state.unreachable");
          default: {
            const unknown: never = listing.state;
            return unknown;
          }
        }
      default: {
        const unknown: never = listing;
        return unknown;
      }
    }
  })();
  const detail =
    listing.kind === "cluster" && listing.state.kind === "invalid"
      ? sayText(t, invalidClusterText(listing.state.problem, idProblemSaid))
      : listing.kind === "broken"
        ? problemText(t, listing.problem)
        : null;
  return (
    <li
      id={rowId(row)}
      ref={indent}
      role="treeitem"
      aria-level={row.depth + 1}
      aria-selected={selected}
      className="tree-row"
      title={listing.kind === "cluster" ? t("clusters.rowTitle", { name, namespace: listing.namespace }) : (detail ?? undefined)}
      onContextMenu={(event) => {
        event.preventDefault();
        onMenu(event.clientX, event.clientY);
      }}
      onClick={onSelect}
      onDoubleClick={onOpen}
    >
      <span className="tree-spacer" aria-hidden="true" />
      <span className="connection-icon" role="img" aria-label={t("clusters.kind")}>
        <Icon name={listing.kind === "broken" ? "broken" : "pods"} />
      </span>
      <span className="connection-text">
        <span className="connection-name">{name}</span>
        {listing.kind === "cluster" && listing.environment && <EnvironmentBadge environment={listing.environment} />}
        {listing.kind === "cluster" && <span className="connection-host">{listing.namespace}</span>}
        {state !== null && (
          <span className="connection-broken" title={detail ?? undefined}>
            {state}
          </span>
        )}
      </span>
      <button
        type="button"
        className="icon-button row-action"
        tabIndex={-1}
        aria-label={t("connections.actions", { name })}
        title={t("connections.actions", { name })}
        onClick={(event) => {
          event.stopPropagation();
          const box = event.currentTarget.getBoundingClientRect();
          onMenu(box.left, box.bottom);
        }}
      >
        <Icon name="more" />
      </button>
    </li>
  );
}

/** A server's environment type: its name as text in its tone, never the color alone. */
function EnvironmentBadge({ environment }: { environment: EnvironmentItem }) {
  const { t } = useTranslation("shell");
  switch (environment.kind) {
    case "type":
      return <span className={badgeClass(environment)}>{environmentName(t, environment.name)}</span>;
    case "unknown":
      return (
        <span className="badge tone-neutral" title={t("tree.unknownType", { label: environment.label })}>
          {environment.label}
        </span>
      );
    case "broken":
      return (
        <span className="badge tone-neutral" title={t("tree.typesProblem", { detail: problemText(t, environment.problem) })}>
          {environment.label}
        </span>
      );
    default: {
      const unknown: never = environment;
      return unknown;
    }
  }
}
