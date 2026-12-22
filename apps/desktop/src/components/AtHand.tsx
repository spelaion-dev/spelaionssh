import { useEffect, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { type AtHand, atHandOf, NOTHING_AT_HAND } from "../atHand";
import type { AtHandItem_Serialize, ConnectionTree_Serialize } from "../bindings";
import { commands, events } from "../bindings";
import { type Connection, displayName, keyText, movedSelection } from "../connections";
import { environmentName } from "../environment";
import { followChanges } from "../follow";
import { LIST_KEYS } from "../shortcuts";
import { buildTree, type Tree } from "../tree";
import { Icon } from "./Icons";

/** The connections as the configuration lists them and the servers at hand (SSH-137), read again
 *  whenever a file of the connections changes or the list does: what the palette and the Servers
 *  menu show, and the side panel's pinned and recent servers. */
export function useAtHand(): { readonly tree: Tree | null; readonly atHand: AtHand } {
  const { t, i18n } = useTranslation("shell");
  const [listing, setListing] = useState<ConnectionTree_Serialize | null>(null);
  const [item, setItem] = useState<AtHandItem_Serialize | null>(null);
  // Each is read once its listener has registered, and again at each change (`followChanges`).
  useEffect(
    () =>
      followChanges(
        (changed) => events.connectionsChanged.listen(changed),
        async () => {
          const result = await commands.listConnections();
          return result.status === "ok" ? result.data : undefined;
        },
        setListing,
      ),
    [],
  );
  useEffect(
    () =>
      followChanges(
        (changed) => events.atHandChanged.listen(changed),
        async () => {
          const result = await commands.atHand();
          return result.status === "ok" ? result.data : undefined;
        },
        setItem,
      ),
    [],
  );
  const tree = useMemo(
    () => (listing ? buildTree(listing, i18n.language, (name) => environmentName(t, name)) : null),
    [listing, i18n.language, t],
  );
  const atHand = useMemo(() => (listing && item ? atHandOf(item, listing.connections) : NOTHING_AT_HAND), [listing, item]);
  return { tree, atHand };
}

type Group = { readonly id: "pinned" | "recent"; readonly servers: readonly Connection[] };

/** The pinned servers, then the recent ones, at the top of the side panel (SSH-137, CONN-9): one
 *  list the keys move through as the tree's (↑ ↓ Home End), scrolled to the server they select
 *  when there are more than fit (SSH-356). Enter or a double click opens the
 *  server, and the menu key, Shift+F10 or the right button open its menu, the tree's own. Nothing
 *  is drawn while there is neither. */
export function AtHandList({
  atHand,
  onOpen,
  onMenu,
}: {
  atHand: AtHand;
  onOpen: (connection: Connection) => void;
  onMenu: (connection: Connection, x: number, y: number) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [selected, setSelected] = useState<string | null>(null);
  const groups: Group[] = [
    { id: "pinned" as const, servers: atHand.pinned },
    { id: "recent" as const, servers: atHand.recent },
  ].filter((group) => group.servers.length > 0);
  const servers = groups.flatMap((group) => group.servers.map((connection) => ({ group: group.id, connection })));
  if (servers.length === 0) return null;
  const optionId = (group: string, connection: Connection) => `${id}-${group}-${encodeURIComponent(keyText(connection.key))}`;
  const index = servers.findIndex((entry) => optionId(entry.group, entry.connection) === selected);
  const current = index >= 0 ? servers[index] : undefined;

  const menuAt = (group: string, connection: Connection) => {
    const box = document.getElementById(optionId(group, connection))?.getBoundingClientRect();
    onMenu(connection, box ? box.left + box.width / 2 : 0, box ? box.bottom : 0);
  };
  const onKey = (event: React.KeyboardEvent) => {
    const moved = movedSelection(event.key, index, servers.length);
    if (moved !== null) {
      event.preventDefault();
      const target = servers[moved];
      if (target) {
        const option = optionId(target.group, target.connection);
        setSelected(option);
        document.getElementById(option)?.scrollIntoView({ block: "nearest" });
      }
      return;
    }
    if (!current) return;
    if (event.key === LIST_KEYS.open) {
      event.preventDefault();
      onOpen(current.connection);
    } else if (event.key === LIST_KEYS.menu || (event.shiftKey && event.key === LIST_KEYS.menuWithShift)) {
      event.preventDefault();
      menuAt(current.group, current.connection);
    }
  };

  return (
    <div
      className="at-hand"
      role="listbox"
      aria-label={t("atHand.list")}
      tabIndex={0}
      aria-activedescendant={current ? optionId(current.group, current.connection) : undefined}
      onKeyDown={onKey}
      onFocus={() => {
        const first = servers[0];
        if (!current && first) setSelected(optionId(first.group, first.connection));
      }}
    >
      {groups.map((group) => (
        <div key={group.id} role="group" aria-labelledby={`${id}-${group.id}`}>
          <div id={`${id}-${group.id}`} className="at-hand-heading">
            {t(group.id === "pinned" ? "atHand.pinned" : "atHand.recent")}
          </div>
          {group.servers.map((connection) => {
            const option = optionId(group.id, connection);
            const listing = connection.listing;
            return (
              <div
                key={option}
                id={option}
                role="option"
                aria-selected={option === selected}
                className="tree-row"
                onClick={() => setSelected(option)}
                onDoubleClick={() => onOpen(connection)}
                onContextMenu={(event) => {
                  event.preventDefault();
                  setSelected(option);
                  onMenu(connection, event.clientX, event.clientY);
                }}
              >
                <Icon name={group.id === "pinned" ? "pin" : "recent"} />
                <span className="connection-text">
                  <span className="connection-name">{displayName(connection)}</span>
                  {listing.kind === "server" && <span className="connection-host">{listing.host}</span>}
                </span>
              </div>
            );
          })}
        </div>
      ))}
    </div>
  );
}
