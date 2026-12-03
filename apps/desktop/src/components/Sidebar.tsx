import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ConnectionKeyItem_Serialize, EnvironmentItem } from "../bindings";
import { commands } from "../bindings";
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
import { errorText } from "../errorText";
import { LIST_KEYS, SHORTCUTS, shortcutText } from "../shortcuts";
import {
  buildTree,
  folderOf,
  foldersAbove,
  isSelected,
  moveTargets,
  parentIndex,
  parseFilter,
  type Row,
  type Selection,
  selectionOf,
  serverCount,
  type Tree,
  visibleRows,
} from "../tree";
import { ConnectionDialog } from "./ConnectionDialog";
import { DeleteConnection } from "./DeleteConnection";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";
import { MoveConnection } from "./MoveConnection";
import { ProfilesDialog } from "./ProfilesDialog";

type TreeState =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly tree: Tree; readonly count: number }
  | { readonly kind: "failed"; readonly message: string };

type DialogState =
  | { readonly kind: "none" }
  | { readonly kind: "add" }
  | { readonly kind: "edit"; readonly key: ConnectionKey; readonly form: Form; readonly said: ReadonlySet<Section> }
  | { readonly kind: "profiles" }
  | { readonly kind: "delete"; readonly connection: Connection }
  | { readonly kind: "move"; readonly connection: Connection };

type MenuState = { readonly row: Row; readonly x: number; readonly y: number };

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
 *  folder or with "Move to…". The configuration reads, writes and moves every file. */
export function Sidebar({
  onHide,
  onOpen,
  activeKey,
  followActiveTab,
}: {
  onHide: () => void;
  onOpen: (connection: Connection) => void;
  /** The server of the tab in front, if the tab is a connection's. */
  activeKey: ConnectionKey | null;
  followActiveTab: boolean;
}) {
  const { t, i18n } = useTranslation("shell");
  const [state, setState] = useState<TreeState>({ kind: "loading" });
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const [filter, setFilter] = useState("");
  const [selection, setSelection] = useState<Selection | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [dialog, setDialog] = useState<DialogState>({ kind: "none" });
  const [notice, setNotice] = useState<string | null>(null);
  const [drag, setDrag] = useState<Drag | null>(null);
  const treeRef = useRef<HTMLUListElement>(null);
  const hide = t("sidePanel.hide");
  const add = t("connections.new");

  const reveal = useCallback((key: ConnectionKey) => {
    setExpanded((current) => new Set([...current, ...foldersAbove(key.id)]));
    setSelection({ kind: "server", key });
  }, []);

  const reload = useCallback(
    async (select?: ConnectionKey) => {
      const result = await commands.listConnections();
      if (result.status === "ok") {
        setState({ kind: "loaded", tree: buildTree(result.data, i18n.language), count: result.data.connections.length });
        if (select) reveal(select);
      } else {
        setState({ kind: "failed", message: errorText(t, "list", result.error) });
      }
    },
    [i18n.language, t, reveal],
  );
  useEffect(() => {
    void reload();
  }, [reload]);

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

  useEffect(() => {
    if (currentId) document.getElementById(currentId)?.scrollIntoView({ block: "nearest" });
  }, [currentId]);

  const toggle = (path: string, open?: boolean) =>
    setExpanded((now) => {
      const next = new Set(now);
      if (open ?? !next.has(path)) next.add(path);
      else next.delete(path);
      return next;
    });

  const open = (connection: Connection) => {
    if (connection.listing.kind === "server") onOpen(connection);
  };
  const edit = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.connectionFields(connection.key);
    if (result.status === "ok") {
      setDialog({ kind: "edit", key: connection.key, form: formOf(result.data), said: sectionsSaid(result.data) });
    } else {
      setNotice(errorText(t, "read", result.error));
    }
  };
  const duplicate = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.duplicateConnection(connection.key, t("connections.copyName", { name: displayName(connection) }));
    if (result.status === "ok") await reload(result.data);
    else setNotice(errorText(t, "duplicate", result.error));
  };
  const move = async (connection: Connection, folder: string) => {
    if (folder === folderOf(connection.key.id)) return;
    setNotice(null);
    const result = await commands.moveConnection(connection.key, folder);
    if (result.status === "ok") await reload(result.data);
    else setNotice(errorText(t, "move", result.error));
  };
  const focusTree = () => treeRef.current?.focus();
  const closeDialog = () => {
    setDialog({ kind: "none" });
    focusTree();
  };
  const afterSaved = (key: ConnectionKeyItem_Serialize) => {
    closeDialog();
    void reload(key);
  };
  /** Saved while its editor stays open (to test it): the tree shows it as it is now. */
  const afterChanged = (key: ConnectionKeyItem_Serialize) => void reload(key);

  const menuItems = (row: Row): MenuItem[] => {
    if (row.kind === "folder") {
      return [
        row.expanded
          ? { id: "collapse", label: t("tree.collapse"), onSelect: () => toggle(row.folder.path, false) }
          : { id: "expand", label: t("tree.expand"), onSelect: () => toggle(row.folder.path, true) },
      ];
    }
    const connection = row.connection;
    const loads = connection.listing.kind === "server";
    return [
      { id: "open", label: t("connections.open"), disabled: !loads, onSelect: () => open(connection) },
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
      const target = rows[moved];
      if (target) setSelection(selectionOf(target));
      return;
    }
    if (!current) return;
    const next = rows[index + 1];
    if (event.key === "ArrowRight" && current.kind === "folder") {
      event.preventDefault();
      if (!current.expanded) toggle(current.folder.path, true);
      else if (next && next.depth > current.depth) setSelection(selectionOf(next));
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      if (current.kind === "folder" && current.expanded && terms.length === 0) {
        toggle(current.folder.path, false);
      } else {
        const parent = rows[parentIndex(rows, index)];
        if (parent) setSelection(selectionOf(parent));
      }
    } else if (event.key === LIST_KEYS.open) {
      event.preventDefault();
      if (current.kind === "folder") toggle(current.folder.path);
      else open(current.connection);
    } else if (event.key === LIST_KEYS.edit && current.kind === "server" && current.connection.listing.kind === "server") {
      event.preventDefault();
      void edit(current.connection);
    } else if (event.key === LIST_KEYS.delete && current.kind === "server") {
      event.preventDefault();
      setDialog({ kind: "delete", connection: current.connection });
    } else if (event.key === LIST_KEYS.menu || (event.shiftKey && event.key === LIST_KEYS.menuWithShift)) {
      event.preventDefault();
      menuAtRow(current);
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
  const empty = loaded && state.count === 0;
  const matching = serverCount(rows);
  return (
    <aside id="connections-panel" className="sidebar" aria-labelledby="connections-title">
      <div className="sidebar-header">
        <h2 id="connections-title" className="sidebar-title">
          {t("views.connections")}
        </h2>
        <button type="button" className="icon-button" aria-label={add} title={add} onClick={() => setDialog({ kind: "add" })}>
          <Icon name="add" />
        </button>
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
          aria-label={hide}
          title={t("withShortcut", { label: hide, shortcut: shortcutText(SHORTCUTS.toggleSidePanel) })}
          onClick={onHide}
        >
          <Icon name="hideSidePanel" />
        </button>
      </div>
      {loaded && !empty && (
        <div className="tree-filter">
          <Icon name="search" />
          <input
            type="search"
            className="tree-filter-input"
            aria-label={t("tree.filter")}
            placeholder={t("tree.filterPlaceholder")}
            spellCheck={false}
            autoComplete="off"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
            onKeyDown={onFilterKey}
          />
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
          tabIndex={0}
          aria-activedescendant={currentId ?? undefined}
          data-drop-folder=""
          data-drop-target={drag?.target === "" || undefined}
          data-dragging={drag?.moving || undefined}
          onKeyDown={onTreeKey}
          onFocus={() => {
            if (!current && rows[0]) setSelection(selectionOf(rows[0]));
          }}
        >
          {rows.map((row) => (
            <TreeRow
              key={row.kind === "folder" ? `folder:${row.folder.path}` : keyText(row.connection.key)}
              row={row}
              selected={isSelected(row, selection)}
              dropTarget={row.kind === "folder" && drag?.target === row.folder.path}
              onSelect={() => setSelection(selectionOf(row))}
              onToggle={() => {
                if (row.kind === "folder") toggle(row.folder.path);
              }}
              onOpen={() => {
                if (row.kind === "server") open(row.connection);
              }}
              onMenu={(x, y) => {
                setSelection(selectionOf(row));
                setMenu({ row, x, y });
              }}
              onDragStart={(x, y) => {
                if (row.kind === "server") setDrag({ connection: row.connection, x, y, moving: false, target: null });
              }}
            />
          ))}
        </ul>
      )}
      {selectedServer?.listing.kind === "broken" && (
        <p className="sidebar-banner" role="status">
          <Icon name="broken" />
          <span>{selectedServer.listing.problem}</span>
        </p>
      )}
      {current?.kind === "folder" && current.folder.problem !== null && (
        <p className="sidebar-banner" role="status">
          <Icon name="broken" />
          <span>{t("tree.folderProblem", { detail: current.folder.problem })}</span>
        </p>
      )}
      {notice !== null && (
        <p className="sidebar-banner" role="alert">
          <Icon name="error" />
          <span>{notice}</span>
        </p>
      )}
      {menu && (
        <Menu
          x={menu.x}
          y={menu.y}
          label={t("connections.actions", {
            name: menu.row.kind === "folder" ? menu.row.folder.name : displayName(menu.row.connection),
          })}
          items={menuItems(menu.row)}
          onClose={() => setMenu(null)}
        />
      )}
      {dialog.kind === "add" && (
        <ConnectionDialog
          mode={{ kind: "add" }}
          initial={EMPTY_FORM}
          said={NEW_SERVER_SECTIONS}
          onCancel={closeDialog}
          onSaved={afterSaved}
          onChanged={afterChanged}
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
        />
      )}
      {dialog.kind === "profiles" && <ProfilesDialog onClose={closeDialog} />}
      {dialog.kind === "move" && tree && (
        <MoveConnection connection={dialog.connection} targets={moveTargets(tree)} onCancel={closeDialog} onMoved={afterSaved} />
      )}
      {dialog.kind === "delete" && (
        <DeleteConnection
          connection={dialog.connection}
          onCancel={closeDialog}
          onDeleted={() => {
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
  const text = row.kind === "folder" ? `folder:${row.folder.path}` : `server:${keyText(row.connection.key)}`;
  return `tree-${encodeURIComponent(text)}`;
}

function TreeRow({
  row,
  selected,
  dropTarget,
  onSelect,
  onToggle,
  onOpen,
  onMenu,
  onDragStart,
}: {
  row: Row;
  selected: boolean;
  dropTarget: boolean;
  onSelect: () => void;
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
        data-drop-folder={folder.path}
        data-drop-target={dropTarget || undefined}
        title={folder.description ?? undefined}
        onContextMenu={onContextMenu}
        onClick={() => {
          onSelect();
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
  const connection = row.connection;
  const listing = connection.listing;
  // In the tree, a file that does not load is named by its file, its folder being above it.
  const name = listing.kind === "server" ? displayName(connection) : connection.key.id.slice(folderOf(connection.key.id).length).replace(/^\//, "");
  return (
    <li
      id={rowId(row)}
      ref={indent}
      role="treeitem"
      aria-level={row.depth + 1}
      aria-selected={selected}
      className="tree-row"
      onContextMenu={onContextMenu}
      onClick={onSelect}
      onDoubleClick={onOpen}
      onPointerDown={(event) => {
        if (event.button === 0) onDragStart(event.clientX, event.clientY);
      }}
    >
      <span className="tree-spacer" aria-hidden="true" />
      <Icon name={listing.kind === "server" ? "connection" : "broken"} />
      <span className="connection-text">
        <span className="connection-name">{name}</span>
        {listing.kind === "server" && listing.environment && <EnvironmentBadge environment={listing.environment} />}
        {listing.kind === "server" ? (
          <span className="connection-host">{listing.host}</span>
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

/** A server's environment type: its name as text in its tone, never the color alone. */
function EnvironmentBadge({ environment }: { environment: EnvironmentItem }) {
  const { t } = useTranslation("shell");
  switch (environment.kind) {
    case "type":
      return <span className={`badge tone-${environment.tone}`}>{environment.name}</span>;
    case "unknown":
      return (
        <span className="badge tone-neutral" title={t("tree.unknownType", { label: environment.label })}>
          {environment.label}
        </span>
      );
    case "broken":
      return (
        <span className="badge tone-neutral" title={t("tree.typesProblem", { detail: environment.problem })}>
          {environment.label}
        </span>
      );
    default: {
      const unknown: never = environment;
      return unknown;
    }
  }
}
