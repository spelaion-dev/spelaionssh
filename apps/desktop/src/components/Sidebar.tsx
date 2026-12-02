import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AuthMethodItem } from "../bindings";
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
  sameKey,
  sortedForList,
} from "../connections";
import { errorText } from "../errorText";
import { LIST_KEYS, SHORTCUTS, shortcutText } from "../shortcuts";
import { ConnectionDialog } from "./ConnectionDialog";
import { DeleteConnection } from "./DeleteConnection";
import { EmptyState } from "./EmptyState";
import { Icon } from "./Icons";
import { Menu, type MenuItem } from "./Menu";

type ListState =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly connections: readonly Connection[] }
  | { readonly kind: "failed"; readonly message: string };

type DialogState =
  | { readonly kind: "none" }
  | { readonly kind: "add" }
  | { readonly kind: "edit"; readonly key: ConnectionKey; readonly form: Form; readonly fileAuth: readonly AuthMethodItem[] | null }
  | { readonly kind: "delete"; readonly connection: Connection };

type MenuState = { readonly connection: Connection; readonly x: number; readonly y: number };

/** The side panel's connections (SSH-21, CONN-1, CONN-6): a flat list of the personal
 *  connections, read and written by the configuration. A double click or Enter opens one in a
 *  tab; its menu (right click, the menu key or Shift+F10) edits, duplicates or deletes it. */
export function Sidebar({ onHide, onOpen }: { onHide: () => void; onOpen: (connection: Connection) => void }) {
  const { t, i18n } = useTranslation("shell");
  const [list, setList] = useState<ListState>({ kind: "loading" });
  const [selected, setSelected] = useState<ConnectionKey | null>(null);
  const [menu, setMenu] = useState<MenuState | null>(null);
  const [dialog, setDialog] = useState<DialogState>({ kind: "none" });
  const [notice, setNotice] = useState<string | null>(null);
  const listRef = useRef<HTMLUListElement>(null);
  const hide = t("sidePanel.hide");
  const add = t("connections.new");

  const reload = useCallback(
    async (select?: ConnectionKey) => {
      const result = await commands.listConnections();
      if (result.status === "ok") {
        setList({ kind: "loaded", connections: sortedForList(result.data, i18n.language) });
        if (select) setSelected(select);
      } else {
        setList({ kind: "failed", message: errorText(t, "list", result.error) });
      }
    },
    [i18n.language, t],
  );
  useEffect(() => {
    void reload();
  }, [reload]);

  const connections = list.kind === "loaded" ? list.connections : [];
  const index = selected ? connections.findIndex((c) => sameKey(c.key, selected)) : -1;
  const current = index >= 0 ? connections[index] : undefined;

  const open = (connection: Connection) => {
    if (connection.listing.kind === "server") onOpen(connection);
  };
  const edit = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.connectionFields(connection.key);
    if (result.status === "ok") {
      setDialog({ kind: "edit", key: connection.key, form: formOf(result.data), fileAuth: result.data.auth });
    } else {
      setNotice(errorText(t, "read", result.error));
    }
  };
  const duplicate = async (connection: Connection) => {
    setNotice(null);
    const result = await commands.duplicateConnection(
      connection.key,
      t("connections.copyName", { name: displayName(connection) }),
    );
    if (result.status === "ok") await reload(result.data);
    else setNotice(errorText(t, "duplicate", result.error));
  };
  const focusList = () => listRef.current?.focus();
  const closeDialog = () => {
    setDialog({ kind: "none" });
    focusList();
  };

  const menuItems = (connection: Connection): MenuItem[] => {
    const loads = connection.listing.kind === "server";
    return [
      { id: "open", label: t("connections.open"), disabled: !loads, onSelect: () => open(connection) },
      { id: "edit", label: t("connections.edit"), disabled: !loads, onSelect: () => void edit(connection) },
      { id: "duplicate", label: t("connections.duplicate"), disabled: !loads, onSelect: () => void duplicate(connection) },
      { id: "delete", label: t("connections.delete"), danger: true, onSelect: () => setDialog({ kind: "delete", connection }) },
    ];
  };
  const menuAtRow = (connection: Connection) => {
    const row = document.getElementById(rowId(connection.key));
    const box = row?.getBoundingClientRect();
    setMenu({ connection, x: box ? box.left + box.width / 2 : 0, y: box ? box.bottom : 0 });
  };

  const onListKey = (event: React.KeyboardEvent) => {
    const moved = movedSelection(event.key, index < 0 ? -1 : index, connections.length);
    if (moved !== null) {
      event.preventDefault();
      const target = connections[moved];
      if (target) {
        setSelected(target.key);
        document.getElementById(rowId(target.key))?.scrollIntoView({ block: "nearest" });
      }
      return;
    }
    if (!current) return;
    if (event.key === LIST_KEYS.open) {
      event.preventDefault();
      open(current);
    } else if (event.key === LIST_KEYS.edit && current.listing.kind === "server") {
      event.preventDefault();
      void edit(current);
    } else if (event.key === LIST_KEYS.delete) {
      event.preventDefault();
      setDialog({ kind: "delete", connection: current });
    } else if (event.key === LIST_KEYS.menu || (event.shiftKey && event.key === LIST_KEYS.menuWithShift)) {
      event.preventDefault();
      menuAtRow(current);
    }
  };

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
          aria-label={hide}
          title={t("withShortcut", { label: hide, shortcut: shortcutText(SHORTCUTS.toggleSidePanel) })}
          onClick={onHide}
        >
          <Icon name="hideSidePanel" />
        </button>
      </div>
      {list.kind === "loading" && <p className="sidebar-status">{t("connections.loading")}</p>}
      {list.kind === "failed" && (
        <p className="sidebar-banner" role="alert">
          <Icon name="error" />
          <span>{list.message}</span>
        </p>
      )}
      {list.kind === "loaded" && connections.length === 0 && (
        <EmptyState
          title={t("connections.emptyTitle")}
          text={t("connections.emptyText")}
          action={{ label: add, onClick: () => setDialog({ kind: "add" }) }}
        />
      )}
      {connections.length > 0 && (
        <ul
          ref={listRef}
          className="connection-list"
          role="listbox"
          aria-label={t("connections.listLabel")}
          tabIndex={0}
          aria-activedescendant={current ? rowId(current.key) : undefined}
          onKeyDown={onListKey}
          onFocus={() => {
            if (!current && connections[0]) setSelected(connections[0].key);
          }}
        >
          {connections.map((connection) => {
            const isSelected = current !== undefined && sameKey(current.key, connection.key);
            const listing = connection.listing;
            return (
              <li
                key={keyText(connection.key)}
                id={rowId(connection.key)}
                role="option"
                aria-selected={isSelected}
                className="connection-row"
                onClick={() => setSelected(connection.key)}
                onDoubleClick={() => open(connection)}
                onContextMenu={(event) => {
                  event.preventDefault();
                  setSelected(connection.key);
                  setMenu({ connection, x: event.clientX, y: event.clientY });
                }}
              >
                <Icon name={listing.kind === "server" ? "connection" : "broken"} />
                <span className="connection-text">
                  <span className="connection-name">{displayName(connection)}</span>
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
                  onClick={(event) => {
                    event.stopPropagation();
                    setSelected(connection.key);
                    const box = event.currentTarget.getBoundingClientRect();
                    setMenu({ connection, x: box.left, y: box.bottom });
                  }}
                >
                  <Icon name="more" />
                </button>
              </li>
            );
          })}
        </ul>
      )}
      {current?.listing.kind === "broken" && (
        <p className="sidebar-banner" role="status">
          <Icon name="broken" />
          <span>{current.listing.problem}</span>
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
          label={t("connections.actions", { name: displayName(menu.connection) })}
          items={menuItems(menu.connection)}
          onClose={() => setMenu(null)}
        />
      )}
      {dialog.kind === "add" && (
        <ConnectionDialog
          mode={{ kind: "add" }}
          initial={EMPTY_FORM}
          onCancel={closeDialog}
          onSaved={(key) => {
            closeDialog();
            void reload(key);
          }}
        />
      )}
      {dialog.kind === "edit" && (
        <ConnectionDialog
          mode={{ kind: "edit", key: dialog.key, fileAuth: dialog.fileAuth }}
          initial={dialog.form}
          onCancel={closeDialog}
          onSaved={(key) => {
            closeDialog();
            void reload(key);
          }}
        />
      )}
      {dialog.kind === "delete" && (
        <DeleteConnection
          connection={dialog.connection}
          onCancel={closeDialog}
          onDeleted={() => {
            closeDialog();
            setSelected(null);
            void reload();
          }}
        />
      )}
    </aside>
  );
}

function rowId(key: ConnectionKey): string {
  return `connection-${encodeURIComponent(keyText(key))}`;
}
